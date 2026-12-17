// SPDX-License-Identifier: Apache-2.0
//! 通用计数器的硬件频率。

/// 读取本核的 `CNTFRQ_EL0`，单位为 Hz。
///
/// # Panics
/// 在非 `AArch64` 裸机目标上调用时触发。
#[inline(always)]
pub fn counter_frequency() -> u32 {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none") => {
            let hz: u32;
            // SAFETY: CNTFRQ_EL0 可在 EL1 读取。Moana 也向 EL0 开放通用计数器。
            unsafe {
                core::arch::asm!(
                    "mrs {hz:x}, cntfrq_el0",
                    hz = out(reg) hz,
                    options(nomem, nostack, preserves_flags),
                );
            }
            hz
        },
        _ => unreachable!(),
    }
}
