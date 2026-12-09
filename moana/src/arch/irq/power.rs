// SPDX-License-Identifier: Apache-2.0
//! 中断控制器的运行期快照与电源转换。

use core::array;

use moa_boot::FIRST_SPI;
use moa_mmio::{readl_relaxed, writel_relaxed};
use moa_time::Tick;
use moa_uapi::{ErrorCode, PowerControlOp};

use super::common::{ICENABLER, ICFGR, IGROUPR, IPRIORITYR, ISENABLER, ISPENDR, wait_bits};
use super::dispatch::{self, Irqchip};
use crate::arch::regs;
use crate::config::{KernelConfig, SuspendState};
use crate::kernel::KernelState;
use crate::syscall::{InvocationError, Result};

/// 一组 SPI 的分发器快照。
#[derive(Debug)]
#[repr(C)]
pub(crate) struct SpiBank {
    pub(super) routes: [u64; 32],
    pub(super) priorities: [u32; 8],
    pub(super) config: [u32; 2],
    pub(super) group: u32,
    pub(super) enabled: u32,
    pub(super) pending: u32,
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
            writel_relaxed(base + ISENABLER, self.enabled);
        }
    }
}

pub(super) unsafe fn save_distributor(
    base: usize,
    irq_count: usize,
    banks: &mut [SpiBank],
    read_route: impl Fn(usize) -> u64,
) -> u32 {
    // SAFETY: 当前核独占分发器，并为已实现的 SPI 预留了快照。
    unsafe {
        for (i, bank) in banks.iter_mut().enumerate() {
            let irq = (i + 1) * 32;
            bank.group = readl_relaxed(base + IGROUPR + irq / 8);
            bank.enabled = readl_relaxed(base + ISENABLER + irq / 8);
            bank.pending = readl_relaxed(base + ISPENDR + irq / 8);
            bank.priorities = array::from_fn(|i| readl_relaxed(base + IPRIORITYR + irq + i * 4));
            bank.config = array::from_fn(|i| readl_relaxed(base + ICFGR + irq / 4 + i * 4));
            for j in 0..32.min(irq_count - irq) {
                bank.routes[j] = read_route(irq + j);
            }
        }
        readl_relaxed(base)
    }
}

pub(super) unsafe fn restore_distributor(
    base: usize,
    irq_count: usize,
    banks: &[SpiBank],
    control: u32,
    groups: u32,
    rwp: u32,
    write_route: impl Fn(usize, u64),
) {
    // SAFETY: 当前核独占分发器，恢复顺序与本控制器的 RWP 规则一致。
    unsafe {
        writel_relaxed(base, readl_relaxed(base) & !groups);
        if rwp != 0 {
            assert!(wait_bits(base, rwp, 0));
            writel_relaxed(base, control & !groups);
            assert!(wait_bits(base, rwp, 0));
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
            for j in 0..32.min(irq_count - irq) {
                write_route(irq + j, bank.routes[j]);
            }
            writel_relaxed(base + ICENABLER + irq / 8, !bank.enabled);
            writel_relaxed(base + ISPENDR + irq / 8, bank.pending);
            writel_relaxed(base + ISENABLER + irq / 8, bank.enabled);
        }
        moa_barrier::system_complete();
        writel_relaxed(base, control);
        if rwp != 0 {
            assert!(wait_bits(base, rwp, 0));
        }
        moa_barrier::system_complete();
    }
}

pub(super) unsafe fn suspend_with<C: KernelConfig, I: Irqchip>(
    config: &I::Config,
    kernel: &mut KernelState,
    state: &SuspendState,
    op: PowerControlOp,
    alarm: Option<&Tick>,
    enter: impl FnOnce(&mut KernelState) -> Result<i32>,
) -> Result<i32> {
    let cpuid = kernel.cpuid;
    let irq_count = kernel.irq.lines.len();
    let offline = op == PowerControlOp::Offline;
    let light = op == PowerControlOp::SuspendLight;
    let busy = InvocationError::new(ErrorCode::ResourceBusy);
    let mut masked = [0u32; 32];
    // SAFETY: IRQ 已屏蔽。关停的 SPI 属于本核，返回前恢复原启用状态。
    unsafe {
        if offline {
            for intid in FIRST_SPI..irq_count {
                let irq: u32 = (intid as u64).truncate();
                if kernel.irq.spi_is_routed(intid) && dispatch::irqchip_irq_enabled::<C>(irq) {
                    masked[irq as usize / 32] |= 1 << (irq % 32);
                    dispatch::irqchip_set_masked::<C>(cpuid, irq, true);
                }
            }
        }
        let saved = (!light).then(|| I::save_local(config, cpuid));
        let distributor = state
            .save_distributor
            .then(|| dispatch::irqchip_save_distributor::<C>(irq_count, kernel.power.spi_save));
        let interrupted =
            dispatch::irqchip_pending::<C>() || alarm.is_some_and(|d| *d <= regs::counter());
        let quiesce = saved.as_ref().filter(|_| state.quiesce_gic && !interrupted);
        let result = if interrupted {
            if offline { Err(busy) } else { Ok(0) }
        } else if quiesce.is_some_and(|saved| !I::quiesce_local(config, cpuid, saved)) {
            Err(busy)
        } else {
            enter(kernel)
        };
        if matches!(result, Ok(1))
            && let Some(control) = distributor
        {
            dispatch::irqchip_restore_distributor::<C>(irq_count, kernel.power.spi_save, control);
        }
        if let Some(saved) = &saved
            && (quiesce.is_some() || matches!(result, Ok(1)))
        {
            I::restore_local(config, cpuid, saved);
        }
        for (bank, bits) in (0u32..).zip(masked).filter(|(_, bits)| *bits != 0) {
            let mut bits = bits;
            while bits != 0 {
                dispatch::irqchip_set_masked::<C>(cpuid, bank * 32 + bits.trailing_zeros(), false);
                bits &= bits - 1;
            }
        }
        result
    }
}
