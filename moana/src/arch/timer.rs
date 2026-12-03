// SPDX-License-Identifier: Apache-2.0
//! 本核虚拟定时器。

use moa_types::newtype;

newtype! {
    /// 本核虚拟计数器的绝对时刻，单位为 tick。
    pub(crate) struct Tick(u64);
}

/// 用新的绝对截止时刻覆盖比较值，并启用本核虚拟定时器。
///
/// # Safety
///
/// 调用方须屏蔽异常并独占本核虚拟定时器。
#[inline(always)]
pub(super) unsafe fn program_timer(deadline: Tick) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: 调用方独占本核 CNTV，先更新比较值，再开启中断。
            unsafe {
                core::arch::asm!(
                    "msr cntv_cval_el0, {deadline}",
                    "msr cntv_ctl_el0, {enable}",
                    "isb",
                    deadline = in(reg) deadline.value(),
                    enable = in(reg) 1u64,
                    options(nostack, preserves_flags),
                );
            }
        }
        _ => { let _ = deadline; unreachable!() }
    }
}

/// 关闭本核虚拟定时器。
///
/// # Safety
///
/// 调用方须屏蔽异常并独占本核虚拟定时器。
#[inline(always)]
pub(super) unsafe fn disable_timer() {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: 调用方独占本核 CNTV。
            unsafe {
                core::arch::asm!("msr cntv_ctl_el0, xzr", "isb", options(nostack, preserves_flags));
            }
        }
        _ => unreachable!(),
    }
}
