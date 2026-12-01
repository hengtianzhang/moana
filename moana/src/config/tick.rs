// SPDX-License-Identifier: Apache-2.0
//! 本核系统计数器的频率校验。

use super::KernelConfig;

#[moa_sec_macros::init]
pub(super) fn check<C: KernelConfig>() -> bool {
    counter_frequency() == C::COUNTER_FREQUENCY_HZ
}

fn counter_frequency() -> u64 {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            let hz: u64;
            // SAFETY: 内核在 EL1 读取系统计数器频率。
            unsafe {
                core::arch::asm!("mrs {}, cntfrq_el0", out(reg) hz, options(nomem, nostack, preserves_flags));
            }
            hz
        }
        _ => unreachable!(),
    }
}
