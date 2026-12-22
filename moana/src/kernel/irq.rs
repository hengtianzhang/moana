// SPDX-License-Identifier: Apache-2.0
//! 交付设备中断并处理线程调度。

use moa_boot::FIRST_LPI;

use super::KernelState;
use crate::arch::SgiTarget;
use crate::config::KernelConfig;
use crate::object::{IrqState, IrqStatus, NotificationCap};

/// 本核中断控制器及各中断号的交付状态。
#[derive(Debug)]
pub(crate) struct Interrupts {
    /// 加载器交接的中断控制器私有数据，存放在常驻 RAM。
    pub(crate) irqchip_data: &'static [u8],
    /// `GICv3` 按逻辑核号排列的 SGI 目标。
    pub(crate) sgi_targets: &'static [SgiTarget],
    /// 启动拓扑能组成的 SGI 目标组数量。
    pub(crate) sgi_groups: usize,
    pub(crate) lines: &'static mut [*mut IrqState],
    pub(crate) routed_spis: &'static [u32],
    pub(crate) lpi_base: u32,
    pub(crate) lpis: &'static mut [*mut IrqState],
}

impl Interrupts {
    pub(super) const fn new() -> Self {
        Self {
            irqchip_data: &[],
            sgi_targets: &[],
            sgi_groups: 0,
            lines: &mut [],
            routed_spis: &[],
            lpi_base: FIRST_LPI,
            lpis: &mut [],
        }
    }
}

pub(crate) const fn spi_is_routed(routes: &[u32], irq: usize) -> bool {
    routes[irq / 32] & (1 << (irq % 32)) != 0
}

impl KernelState {
    /// 将 IRQ 交付给绑定的通知对象。
    ///
    /// # Safety
    ///
    /// 本核已对中断降优先级，并独占仍处于 active 的中断及其状态。
    #[inline(always)]
    pub(crate) unsafe fn notify_irq<C: KernelConfig>(&mut self, state: &mut IrqState, token: u32) {
        state.status = IrqStatus::AwaitingAck(token);
        // SAFETY: 已登记的 IRQ 对象保活通知能力。
        unsafe { self.signal_irq::<C>(state) };
    }

    /// 向 IRQ 绑定的通知对象发信号。
    ///
    /// # Safety
    /// 中断状态和能力图由本核独占。
    #[inline(always)]
    pub(crate) unsafe fn signal_irq<C: KernelConfig>(&mut self, state: &IrqState) {
        // SAFETY: MDB 关系保活通知对象。
        unsafe {
            if let Some(cap) = NotificationCap::checked_from(&state.notification.cap) {
                self.send_signal(cap.notification::<C>(), cap.badge());
            }
        }
    }
}
