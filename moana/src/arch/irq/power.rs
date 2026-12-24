// SPDX-License-Identifier: Apache-2.0
//! Runtime snapshot and power transition of the interrupt controller.

use core::{array, slice};

use moa_boot::{FIRST_SPI, IrqchipConfig, MAX_GIC_IRQS};
use moa_mmio::{readl_relaxed, writel_relaxed};
use moa_time::Tick;
use moa_uapi::ErrorCode;

use super::common::{
    ICENABLER, ICFGR, IGROUPR, IPRIORITYR, ISENABLER, ISPENDR, wait_rwp, wait_timeout,
};
use super::dispatch::{Irqchip, pending_with};
use super::gicv2::GicV2;
use super::gicv3::GicV3;
use super::its;
use crate::arch::timer;
use crate::config::{KernelConfig, SuspendState};
use crate::kernel::KernelState;
use crate::object::IrqStatus;
use crate::syscall::{InvocationError, Result};

/// Distributor snapshot for a group of SPIs.
#[derive(Debug)]
#[repr(C)]
pub(super) struct SpiBank<R> {
    routes: R,
    pub(super) priorities: [u32; 8],
    pub(super) config: [u32; 2],
    pub(super) group: u32,
    pub(super) enabled: u32,
    pub(super) pending: u32,
}

impl<R> SpiBank<R> {
    pub(super) const fn layout(irq_count: usize) -> (usize, usize) {
        let banks = (irq_count - FIRST_SPI).div_ceil(32);
        (banks * size_of::<Self>(), align_of::<Self>())
    }
}

pub(super) trait IrqchipPower: Irqchip {
    type LocalSnapshot;
    type SpiRoutes;

    const DISTRIBUTOR_RWP: u32;

    const DISTRIBUTOR_GROUPS: u32;

    fn distributor(config: &Self::Config) -> usize;

    /// Bitmap-mask this core SGI/PPI, wait for the local window mask write to take effect.
    unsafe fn mask_local(config: &Self::Config, cpuid: usize, mask: u32, timeout: Tick);

    unsafe fn save_local(config: &Self::Config, cpuid: usize) -> Self::LocalSnapshot;

    unsafe fn quiesce_local(
        config: &Self::Config,
        cpuid: usize,
        saved: &Self::LocalSnapshot,
        timeout: Tick,
    ) -> bool;

    unsafe fn restore_local(
        config: &Self::Config,
        cpuid: usize,
        saved: &Self::LocalSnapshot,
        timeout: Tick,
    );

    unsafe fn save_distributor_config(
        config: &Self::Config,
        irq_count: usize,
        banks: &mut [SpiBank<Self::SpiRoutes>],
    );

    unsafe fn restore_distributor(
        config: &Self::Config,
        irq_count: usize,
        banks: &[SpiBank<Self::SpiRoutes>],
        control: u32,
        timeout: Tick,
    );
}

/// This core SGI/PPI registers used by both controllers share the same offset.
pub(super) struct LocalBank {
    enabled: u32,
    group: u32,
    pending: u32,
    config: u32,
    priority: [u32; 8],
}

impl LocalBank {
    pub(super) unsafe fn save(base: usize) -> Self {
        // SAFETY: This core exclusively owns the register window, IRQ is masked.
        unsafe {
            Self {
                enabled: readl_relaxed(base + ISENABLER),
                group: readl_relaxed(base + IGROUPR),
                pending: readl_relaxed(base + ISPENDR),
                config: readl_relaxed(base + ICFGR + 4),
                priority: array::from_fn(|i| readl_relaxed(base + IPRIORITYR + 4 * i)),
            }
        }
    }

    pub(super) unsafe fn restore(&self, base: usize, restore_pending: impl FnOnce(u32)) {
        // SAFETY: Caller has disabled local interrupt interface. Restore configuration and pending
        // state before enabling.
        unsafe {
            writel_relaxed(base + IGROUPR, self.group);
            writel_relaxed(base + ICFGR + 4, self.config);
            for (i, &priority) in self.priority.iter().enumerate() {
                writel_relaxed(base + IPRIORITYR + 4 * i, priority);
            }
            restore_pending(self.pending);
            writel_relaxed(base + ICENABLER, !self.enabled);
            if self.enabled != 0 {
                writel_relaxed(base + ISENABLER, self.enabled);
            }
        }
    }
}

pub(crate) const fn irqchip_spi_snapshot_layout<C: KernelConfig>(
    irq_count: usize,
) -> (usize, usize) {
    match &C::IRQCHIP {
        IrqchipConfig::GicV2(_) => {
            SpiBank::<<GicV2<C> as IrqchipPower>::SpiRoutes>::layout(irq_count)
        },
        IrqchipConfig::GicV3(_) => {
            SpiBank::<<GicV3<C> as IrqchipPower>::SpiRoutes>::layout(irq_count)
        },
    }
}

/// After the loader completes interrupt routing, record the fixed SPI configuration during runtime.
#[moa_sec_macros::init]
pub(crate) unsafe fn irqchip_init_spi_snapshot<C: KernelConfig>(
    irq_count: usize,
    storage: &mut [u8],
) {
    // SAFETY: Allocated according to controller layout, MMIO window is installed.
    unsafe {
        match &C::IRQCHIP {
            IrqchipConfig::GicV2(config) => {
                GicV2::<C>::save_distributor_config(
                    config,
                    irq_count,
                    spi_snapshot::<GicV2<C>>(storage),
                );
            },
            IrqchipConfig::GicV3(config) => {
                GicV3::<C>::save_distributor_config(
                    config,
                    irq_count,
                    spi_snapshot::<GicV3<C>>(storage),
                );
            },
        }
    }
}

pub(crate) unsafe fn irqchip_suspend<C: KernelConfig>(
    kernel: &mut KernelState,
    state: &SuspendState,
    offline: bool,
    alarm: Option<&Tick>,
    enter: impl FnOnce(&mut KernelState) -> Result<i32>,
) -> Result<i32> {
    // SAFETY: Caller exclusively accesses the kernel and local interfaces while IRQs are disabled.
    unsafe {
        match &C::IRQCHIP {
            IrqchipConfig::GicV2(config) => {
                suspend_with::<GicV2<C>, C>(config, kernel, state, offline, alarm, enter)
            },
            IrqchipConfig::GicV3(config) => {
                suspend_with::<GicV3<C>, C>(config, kernel, state, offline, alarm, enter)
            },
        }
    }
}

#[moa_sec_macros::init]
pub(super) unsafe fn save_distributor_config<R>(
    base: usize,
    irq_count: usize,
    banks: &mut [SpiBank<R>],
    save_routes: impl Fn(usize, usize, &mut R),
) {
    // SAFETY: The loader has committed a fixed SPI configuration, and the current core holds
    // exclusive access to the snapshot buffer.
    unsafe {
        for (i, bank) in banks.iter_mut().enumerate() {
            let irq = (i + 1) * 32;
            bank.group = readl_relaxed(base + IGROUPR + irq / 8);
            bank.priorities = array::from_fn(|i| readl_relaxed(base + IPRIORITYR + irq + i * 4));
            bank.config = array::from_fn(|i| readl_relaxed(base + ICFGR + irq / 4 + i * 4));
            save_routes(irq, 32.min(irq_count - irq), &mut bank.routes);
        }
    }
}

unsafe fn save_distributor_state<R>(base: usize, banks: &mut [SpiBank<R>]) -> u32 {
    // SAFETY: Enter the deep sleep path of the last core. The distributor is exclusively held by
    // the current core.
    unsafe {
        for (i, bank) in banks.iter_mut().enumerate() {
            let offset = (i + 1) * size_of::<u32>();
            bank.enabled = readl_relaxed(base + ISENABLER + offset);
            bank.pending = readl_relaxed(base + ISPENDR + offset);
        }
        readl_relaxed(base)
    }
}

pub(super) unsafe fn restore_distributor<I: IrqchipPower>(
    base: usize,
    irq_count: usize,
    banks: &[SpiBank<I::SpiRoutes>],
    control: u32,
    timeout: Tick,
    restore_routes: impl Fn(usize, usize, &I::SpiRoutes),
) {
    // SAFETY: This core has exclusive access to the distributor. The restore sequence follows this
    // controller's RWP rules.
    unsafe {
        let groups = I::DISTRIBUTOR_GROUPS;
        let rwp = I::DISTRIBUTOR_RWP;
        writel_relaxed(base, readl_relaxed(base) & !groups);
        if rwp != 0 {
            wait_rwp(base, rwp, timeout);
            writel_relaxed(base, control & !groups);
            wait_rwp(base, rwp, timeout);
        }
        for (i, bank) in banks.iter().enumerate() {
            let irq = (i + 1) * 32;
            writel_relaxed(base + IGROUPR + irq / 8, bank.group);
            for (i, &priority) in bank.priorities.iter().enumerate() {
                writel_relaxed(base + IPRIORITYR + irq + i * 4, priority);
            }
            for (i, &config) in bank.config.iter().enumerate() {
                writel_relaxed(base + ICFGR + irq / 4 + i * 4, config);
            }
            restore_routes(irq, 32.min(irq_count - irq), &bank.routes);
            writel_relaxed(base + ICENABLER + irq / 8, !bank.enabled);
            if bank.pending != 0 {
                writel_relaxed(base + ISPENDR + irq / 8, bank.pending);
            }
            if bank.enabled != 0 {
                writel_relaxed(base + ISENABLER + irq / 8, bank.enabled);
            }
        }
        moa_barrier::system_complete();
        writel_relaxed(base, control);
        if rwp != 0 {
            wait_rwp(base, rwp, timeout);
        }
        moa_barrier::system_complete();
    }
}

unsafe fn mask_for_suspend<I: IrqchipPower>(
    config: &I::Config,
    kernel: &KernelState,
    offline: bool,
    masked: &mut [u32],
    timeout: Tick,
) -> bool {
    let base = I::distributor(config);
    let lines = &*kernel.irq.lines;
    let mut awaiting = [0_u32; (MAX_GIC_IRQS as usize).div_ceil(32)];
    let mut spis_written = false;
    let mut restore_spis = false;
    // SAFETY: This core IRQ is masked. Access is limited to this core's SGI/PPI and
    // SPIs routed to this core.
    unsafe {
        for (bank, &routes) in kernel.irq.routed_spis.iter().enumerate() {
            // Group 0 is this core's SGI/PPI. All other groups are selected by boot routing.
            let mut candidates = if bank == 0 { u32::MAX } else { routes };
            let mut mask = 0;
            while candidates != 0 {
                let bit = candidates.trailing_zeros();
                let intid = bank * 32 + bit as usize;
                if lines[intid]
                    .as_ref()
                    .is_some_and(|state| matches!(state.status, IrqStatus::AwaitingAck(_)))
                {
                    mask |= 1 << bit;
                }
                candidates &= candidates - 1;
            }
            awaiting[bank] = mask;
            if bank == 0 {
                continue;
            }
            let offset = bank * size_of::<u32>();
            if offline && routes != 0 {
                let enabled = readl_relaxed(base + ISENABLER + offset) & routes;
                // Retain shielding for pending lines. Upon restoration, enable only the SPI that
                // was temporarily disabled during deactivation.
                let saved = enabled & !mask;
                masked[bank] = saved;
                restore_spis |= saved != 0;
                mask |= enabled;
            }
            if mask != 0 {
                writel_relaxed(base + ICENABLER + offset, mask);
                spis_written = true;
            }
        }
        let local = awaiting[0];
        if local != 0 {
            I::mask_local(config, kernel.cpuid(), local, timeout);
        }
        if spis_written && I::DISTRIBUTOR_RWP != 0 {
            wait_rwp(base, I::DISTRIBUTOR_RWP, timeout);
        }
        if spis_written || local != 0 {
            // All masked writes precede DIR to prevent pending IRQs from being
            // re-delivered during snapshot.
            moa_barrier::system_complete();
            for (bank, &mask) in awaiting[..kernel.irq.routed_spis.len()].iter().enumerate() {
                let mut mask = mask;
                while mask != 0 {
                    let bit = mask.trailing_zeros() as usize;
                    let state = &mut *lines[bank * 32 + bit];
                    let IrqStatus::AwaitingAck(token) = state.status else { unreachable!() };
                    I::end(config, token);
                    state.status = IrqStatus::Disabled;
                    mask &= mask - 1;
                }
            }
        }
    }
    restore_spis
}

unsafe fn unmask_spis(base: usize, masked: &[u32]) {
    moa_barrier::system_complete();
    // SAFETY: The bitmap contains only the SPIs for this core that are currently being closed.
    // Writing a 1 to the register performs a set operation.
    unsafe {
        for (bank, &enabled) in masked.iter().enumerate().skip(1) {
            if enabled != 0 {
                writel_relaxed(base + ISENABLER + bank * size_of::<u32>(), enabled);
            }
        }
    }
    moa_barrier::system_complete();
}

unsafe fn suspend_with<I: IrqchipPower, C: KernelConfig>(
    config: &I::Config,
    kernel: &mut KernelState,
    state: &SuspendState,
    offline: bool,
    alarm: Option<&Tick>,
    enter: impl FnOnce(&mut KernelState) -> Result<i32>,
) -> Result<i32> {
    let cpuid = kernel.cpuid();
    let irq_count = kernel.irq.lines.len();
    let busy = InvocationError::new(ErrorCode::ResourceBusy);
    let base = I::distributor(config);
    let timeout = const { wait_timeout::<C>() };
    // SAFETY: IRQ is masked. The disabled SPI belongs to this core. Restore its original enable
    // state before returning.
    unsafe {
        let interrupted = |kernel: &KernelState| {
            pending_with::<I>(config, kernel.irq.lines)
                || alarm.is_some_and(|d| *d <= timer::counter())
        };
        if interrupted(kernel) {
            return if offline { Err(busy) } else { Ok(0) };
        }
        // Before power loss, convert pending IRQs to a maskable state that can
        // be preserved in a snapshot.
        let mut masked = [0u32; (MAX_GIC_IRQS as usize).div_ceil(32)];
        let spis_masked = mask_for_suspend::<I>(config, kernel, offline, &mut masked, timeout);
        let saved = I::save_local(config, cpuid);
        let distributor = state
            .save_distributor
            .then(|| save_distributor_state(base, spi_snapshot::<I>(kernel.power.spi_save)));
        let mut quiesce = false;
        let result = if interrupted(kernel) {
            if offline { Err(busy) } else { Ok(0) }
        } else {
            let suspend = |kernel: &mut KernelState| {
                quiesce = state.quiesce_gic;
                if quiesce && !I::quiesce_local(config, cpuid, &saved, timeout) {
                    return Err(busy);
                }
                enter(kernel)
            };
            if offline || kernel.power.its.is_empty() {
                suspend(kernel)
            } else if its::save_disable::<C>(kernel.power.its, timeout) {
                // After ITS goes idle, check for pending interrupts, then
                // disable the local interface.
                let result = if interrupted(kernel) { Ok(0) } else { suspend(kernel) };
                its::restore::<C>(kernel.power.its, timeout);
                result
            } else {
                Err(busy)
            }
        };
        if matches!(result, Ok(1))
            && let Some(control) = distributor
        {
            I::restore_distributor(
                config,
                irq_count,
                spi_snapshot::<I>(kernel.power.spi_save),
                control,
                timeout,
            );
        }
        if quiesce || matches!(result, Ok(1)) {
            I::restore_local(config, cpuid, &saved, timeout);
        }
        if spis_masked {
            unmask_spis(base, &masked[..kernel.irq.routed_spis.len()]);
        }
        result
    }
}

const unsafe fn spi_snapshot<I: IrqchipPower>(storage: &mut [u8]) -> &mut [SpiBank<I::SpiRoutes>] {
    if storage.is_empty() {
        return &mut [];
    }
    let count = storage.len() / size_of::<SpiBank<I::SpiRoutes>>();
    // SAFETY: The snapshot layout allocation and zeroing of storage is initiated on I, and the
    // caller exclusively owns the buffer.
    unsafe { slice::from_raw_parts_mut(storage.as_mut_ptr().cast(), count) }
}
