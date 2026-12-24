// SPDX-License-Identifier: Apache-2.0
//! Kernel's this core halt entry point.

/// Permanently halt this core. The bare-metal kernel continues to wait upon
/// receiving a wakeup event.
#[cold]
pub fn __halt() -> ! {
    loop {
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                // SAFETY: The kernel halts at EL1 and, upon wakeup, only
                // continues executing the wait loop.
                unsafe { core::arch::asm!("wfe", "wfi", options(nostack, preserves_flags)) };
            },
            _ => {
                moa_barrier::cpu_relax();
            },
        }
    }
}
