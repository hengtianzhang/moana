// SPDX-License-Identifier: Apache-2.0
//! 内核的本核停机入口。

/// 永久停驻本核。裸机内核收到唤醒事件后继续等待。
#[cold]
pub fn __halt() -> ! {
    loop {
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                // SAFETY: 内核在 EL1 停机，唤醒后只继续执行等待循环。
                unsafe { core::arch::asm!("wfe", "wfi", options(nostack, preserves_flags)) };
            },
            _ => {
                moa_barrier::cpu_relax();
            },
        }
    }
}
