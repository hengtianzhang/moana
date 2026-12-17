// SPDX-License-Identifier: Apache-2.0
//! 保护内核输入校验与后续的推测访存。

const SPECTRE_V1_ENABLED: bool = cfg!(moa_harden_v1)
    && cfg!(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"));

/// 启用 Spectre-v1 缓解时，阻止后续指令越过输入校验推测执行。
#[inline(always)]
pub(crate) fn speculation_barrier() {
    if const { SPECTRE_V1_ENABLED } {
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                // SAFETY: DSB NSH 与 ISB 约束本核推测执行。此处无跨核排序要求。
                unsafe { core::arch::asm!("dsb nsh", "isb", options(nostack, preserves_flags)) };
            }
            _ => unreachable!(),
        }
    }
}

/// 启用 Spectre-v1 缓解时，将越界下标替换为零并约束推测访存。
///
/// 调用方须检查原始下标，并保证回退到第零项时不会越过权限边界。
#[inline(always)]
pub(crate) fn mask_index_for_speculation(index: u64, len: u64) -> u64 {
    if const { SPECTRE_V1_ENABLED } {
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                let masked;
                // SAFETY: CMP 与 CSEL 建立数据依赖，CSDB 约束使用其结果的推测访存。
                unsafe {
                    core::arch::asm!(
                        "cmp {index}, {len}",
                        "csel {masked}, {index}, xzr, lo",
                        "hint #20",
                        index = in(reg) index,
                        len = in(reg) len,
                        masked = lateout(reg) masked,
                        options(nostack),
                    );
                }
                masked
            }
            _ => {
                let _ = len;
                unreachable!()
            }
        }
    } else {
        index
    }
}

/// 用校验结果约束推测访存使用的指针。非零的 `mismatch` 选择翻译窗口外的地址。
///
/// 须在按校验结果分支之前调用。调用方仍负责处理校验失败。
#[inline(always)]
pub(crate) fn mask_pointer_for_speculation<T>(pointer: *mut T, mismatch: u64) -> *mut T {
    if const { SPECTRE_V1_ENABLED } {
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                use moa_boot::USER_STACK_TOP;

                let masked;
                // SAFETY: CSDB 约束使用 CSEL 结果的访存。用户地址上界位于两个翻译窗口之间。
                unsafe {
                    core::arch::asm!(
                        "cmp {mismatch}, #0",
                        "csel {masked}, {pointer}, {invalid_address}, eq",
                        "hint #20",
                        mismatch = in(reg) mismatch,
                        pointer = in(reg) pointer,
                        invalid_address = in(reg) USER_STACK_TOP,
                        masked = lateout(reg) masked,
                        options(nostack),
                    );
                }
                masked
            }
            _ => {
                let _ = mismatch;
                unreachable!()
            }
        }
    } else {
        pointer
    }
}
