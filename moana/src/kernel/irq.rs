// SPDX-License-Identifier: Apache-2.0
//! 交付设备中断并处理线程调度。

use super::{CapAddress, CapabilityKind, KernelState};
use crate::config::KernelConfig;
use crate::object::{Notification, Tcb};

impl KernelState {
    /// 屏蔽已交付中断并发送通知，然后执行 MCS 调度出口。
    ///
    /// # Safety
    ///
    /// 异常入口已保存当前现场；所有对象、内部能力槽和队列由本核独占。
    pub(crate) unsafe fn handle_irq<C: KernelConfig, const RAM_BASE: u64>(
        &mut self,
        current: *mut Tcb,
        irq: u32,
        now: u64,
    ) -> *mut Tcb {
        // SAFETY: 入口保证对象有效，通知能力的 MDB 关系保持对象存活。
        unsafe {
            self.account::<C, RAM_BASE>(current, now);
            if let Some(&state) = self.irq.lines.get(irq as usize) {
                #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
                {
                    self.irq.gic.mask_irq::<C>(irq, true);
                }
                if !state.is_null() {
                    (*state).enabled_by_ack = false;
                    let notification = &(*state).notification.cap;
                    if notification.is_kind(CapabilityKind::Notification) {
                        let target = CapAddress::pointer::<Notification>(notification);
                        let badge = notification.data();
                        self.send_signal(target, badge);
                    }
                }
            }
            self.finish_schedule::<C, RAM_BASE>(current, now)
        }
    }
}
