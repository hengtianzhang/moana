// SPDX-License-Identifier: Apache-2.0
//! 本核的异常屏蔽。

/// 在 `AArch64` 内核态设置本核的 DAIF 屏蔽位，屏蔽调试异常、SError、IRQ 和 FIQ。
#[inline(always)]
pub(crate) fn disable_exceptions() {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: 内核在 EL1 执行，可以设置本核的异常屏蔽位。
            unsafe { core::arch::asm!("msr daifset, #0xf", options(nostack, preserves_flags)) };
        }
        _ => unreachable!(),
    }
}
