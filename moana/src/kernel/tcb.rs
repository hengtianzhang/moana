// SPDX-License-Identifier: Apache-2.0
//! 本核当前线程的控制块。

use crate::arch::TrapFrame;

pub(crate) struct Tcb {
    pub(crate) frame: TrapFrame,
}

impl Tcb {
    /// 读取本核当前 TCB 的指针，空指针表示尚未选中线程。
    #[inline]
    pub(crate) fn current() -> *mut Self {
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                let tcb: *mut Self;
                // SAFETY: 内核在 EL1 读取本核的线程指针。
                unsafe {
                    core::arch::asm!(
                        "mrs {}, tpidr_el1",
                        out(reg) tcb,
                        options(nomem, nostack, preserves_flags),
                    );
                }
                tcb
            }
            _ => unreachable!(),
        }
    }

    /// 设置本核当前 TCB 的指针，传入空指针可清除当前线程。
    ///
    /// # Safety
    /// 调用时须屏蔽异常。选中的 TCB 须由本核独占并保持地址稳定，
    /// 直到线程再次陷入内核并被换出。返回用户态前须准备好有效的 EL0 现场。
    #[inline]
    pub(crate) unsafe fn set_current(tcb: *mut Self) {
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                // SAFETY: 调用方保证本核独占线程选择及目标 TCB。
                unsafe {
                    core::arch::asm!(
                        "msr tpidr_el1, {}",
                        in(reg) tcb,
                        options(nostack, preserves_flags),
                    );
                }
            }
            _ => {
                let _ = tcb;
                unreachable!()
            }
        }
    }
}
