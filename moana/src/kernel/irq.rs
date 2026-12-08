// SPDX-License-Identifier: Apache-2.0
//! 交付设备中断并处理线程调度。

use moa_time::Tick;

use super::{CapabilityKind, KernelState};
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
use crate::arch::Gic;
use crate::config::KernelConfig;
use crate::object::{IrqState, Notification, Tcb};

/// 本核中断控制器及各中断号的交付状态。
#[derive(Debug)]
pub(crate) struct Interrupts {
    #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
    pub(crate) gic: Gic,
    pub(crate) lines: &'static mut [*mut IrqState],
    pub(crate) routed_spis: &'static [u32],
}

impl Interrupts {
    pub(super) const fn new() -> Self {
        Self {
            #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
            gic: Gic::new(),
            lines: &mut [],
            routed_spis: &[],
        }
    }

    pub(crate) fn spi_is_routed(&self, irq: usize) -> bool {
        self.routed_spis[irq / 32] & (1 << (irq % 32)) != 0
    }
}

impl KernelState {
    /// 屏蔽已交付中断并发送通知，然后执行 MCS 调度出口。
    ///
    /// # Safety
    ///
    /// 异常入口已保存当前现场；所有对象、内部能力槽和队列由本核独占。
    pub(crate) unsafe fn handle_irq<C: KernelConfig>(
        &mut self,
        current: *mut Tcb,
        irq: u32,
        now: Tick,
    ) -> *mut Tcb {
        // SAFETY: 入口保证对象有效，通知能力的 MDB 关系保持对象存活。
        unsafe {
            self.account::<C>(current, now);
            if let Some(&state) = self.irq.lines.get(irq as usize) {
                #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
                {
                    self.irq.gic.mask_irq::<C>(irq, true);
                }
                if !state.is_null() {
                    (*state).enabled_by_ack = false;
                    let notification = &(*state).notification.cap;
                    if notification.is_kind(CapabilityKind::Notification) {
                        let target = notification.pointer::<Notification>();
                        let badge = notification.data();
                        self.send_signal(target, badge);
                    }
                }
            }
            self.finish_schedule::<C>(current, now)
        }
    }
}
