// SPDX-License-Identifier: Apache-2.0
//! 中断控制器的运行期快照与电源转换。

use core::{array, slice};

use moa_boot::{FIRST_SPI, MAX_GIC_IRQS};
use moa_mmio::{readl_relaxed, writel_relaxed};
use moa_time::Tick;
use moa_uapi::ErrorCode;

use super::common::{
    ICENABLER, ICFGR, IGROUPR, IPRIORITYR, ISENABLER, ISPENDR, MaskWait, wait_timeout,
};
use super::dispatch::Irqchip;
use crate::arch::timer;
use crate::config::{KernelConfig, SuspendState};
use crate::kernel::KernelState;
use crate::syscall::{InvocationError, Result};

/// 一组 SPI 的分发器快照。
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

/// 两种控制器的本核 SGI/PPI 寄存器使用相同的偏移。
pub(super) struct LocalBank {
    enabled: u32,
    group: u32,
    pending: u32,
    config: u32,
    priority: [u32; 8],
}

impl LocalBank {
    pub(super) unsafe fn save(base: usize) -> Self {
        // SAFETY: 本核独占该寄存器窗口，IRQ 已屏蔽。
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
        // SAFETY: 调用方已静止本地中断接口，先恢复配置和待处理状态再启用。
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

#[moa_sec_macros::init]
pub(super) unsafe fn save_distributor_config<R>(
    base: usize,
    irq_count: usize,
    banks: &mut [SpiBank<R>],
    save_routes: impl Fn(usize, usize, &mut R),
) {
    // SAFETY: 加载器已提交固定的 SPI 配置，当前核独占快照缓冲区。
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
    // SAFETY: 进入最后一核的深睡路径，分发器由当前核独占。
    unsafe {
        for (i, bank) in banks.iter_mut().enumerate() {
            let offset = (i + 1) * size_of::<u32>();
            bank.enabled = readl_relaxed(base + ISENABLER + offset);
            bank.pending = readl_relaxed(base + ISPENDR + offset);
        }
        readl_relaxed(base)
    }
}

pub(super) unsafe fn restore_distributor<I: Irqchip>(
    base: usize,
    irq_count: usize,
    banks: &[SpiBank<I::SpiRoutes>],
    control: u32,
    timeout: Tick,
    restore_routes: impl Fn(usize, usize, &I::SpiRoutes),
) {
    // SAFETY: 当前核独占分发器，恢复顺序与本控制器的 RWP 规则一致。
    unsafe {
        let groups = I::DISTRIBUTOR_GROUPS;
        let wait = MaskWait { status: base, rwp: I::DISTRIBUTOR_RWP };
        writel_relaxed(base, readl_relaxed(base) & !groups);
        if I::DISTRIBUTOR_RWP != 0 {
            wait.complete(timeout);
            writel_relaxed(base, control & !groups);
            wait.complete(timeout);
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
        if I::DISTRIBUTOR_RWP != 0 {
            wait.complete(timeout);
        }
        moa_barrier::system_complete();
    }
}

unsafe fn mask_spis(
    base: usize,
    routed: &[u32],
    masked: &mut [u32],
    rwp: u32,
    timeout: Tick,
) -> bool {
    let mut changed = false;
    // SAFETY: 调用方独占这些 SPI 的路由，寄存器写一清零，其他 SPI 的状态不变。
    unsafe {
        for (bank, (&routes, saved)) in routed.iter().zip(masked).enumerate().skip(1) {
            if routes == 0 {
                continue;
            }
            let offset = bank * size_of::<u32>();
            let enabled = readl_relaxed(base + ISENABLER + offset) & routes;
            if enabled != 0 {
                writel_relaxed(base + ICENABLER + offset, enabled);
                *saved = enabled;
                changed = true;
            }
        }
        if changed {
            if rwp != 0 {
                MaskWait { status: base, rwp }.complete(timeout);
            }
            moa_barrier::system_complete();
        }
    }
    changed
}

unsafe fn unmask_spis(base: usize, masked: &[u32]) {
    moa_barrier::system_complete();
    // SAFETY: 位图只包含本次关闭的本核 SPI，寄存器写一置位。
    unsafe {
        for (bank, &enabled) in masked.iter().enumerate().skip(1) {
            if enabled != 0 {
                writel_relaxed(base + ISENABLER + bank * size_of::<u32>(), enabled);
            }
        }
    }
    moa_barrier::system_complete();
}

pub(super) unsafe fn suspend_with<I: Irqchip, C: KernelConfig>(
    config: &I::Config,
    kernel: &mut KernelState,
    state: &SuspendState,
    offline: bool,
    alarm: Option<&Tick>,
    enter: impl FnOnce(&mut KernelState) -> Result<i32>,
) -> Result<i32> {
    let cpuid = kernel.cpuid;
    let irq_count = kernel.irq.lines.len();
    let busy = InvocationError::new(ErrorCode::ResourceBusy);
    let base = I::distributor(config);
    let timeout = const { wait_timeout::<C>() };
    // SAFETY: IRQ 已屏蔽。关停的 SPI 属于本核，返回前恢复原启用状态。
    unsafe {
        let interrupted = || I::pending(config) || alarm.is_some_and(|d| *d <= timer::counter());
        if interrupted() {
            return if offline { Err(busy) } else { Ok(0) };
        }
        let mut masked = [0u32; (MAX_GIC_IRQS as usize).div_ceil(32)];
        let spis_masked = offline
            && mask_spis(base, kernel.irq.routed_spis, &mut masked, I::DISTRIBUTOR_RWP, timeout);
        let saved = I::save_local(config, cpuid);
        let distributor = state
            .save_distributor
            .then(|| save_distributor_state(base, spi_snapshot::<I>(kernel.power.spi_save)));
        let interrupted = interrupted();
        let quiesce = state.quiesce_gic && !interrupted;
        let result = if interrupted {
            if offline { Err(busy) } else { Ok(0) }
        } else if quiesce && !I::quiesce_local(config, cpuid, &saved, timeout) {
            Err(busy)
        } else {
            enter(kernel)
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

pub(super) const unsafe fn spi_snapshot<I: Irqchip>(
    storage: &mut [u8],
) -> &mut [SpiBank<I::SpiRoutes>] {
    if storage.is_empty() {
        return &mut [];
    }
    let count = storage.len() / size_of::<SpiBank<I::SpiRoutes>>();
    // SAFETY: 启动按 I 的快照布局分配并清零了存储，调用方独占该缓冲区。
    unsafe { slice::from_raw_parts_mut(storage.as_mut_ptr().cast(), count) }
}
