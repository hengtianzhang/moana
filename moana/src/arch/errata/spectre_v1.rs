// SPDX-License-Identifier: Apache-2.0
//! Protect kernel input validation and subsequent speculative memory accesses.

const SPECTRE_V1_ENABLED: bool = cfg!(moa_harden_v1)
    && cfg!(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"));

/// When Spectre-v1 mitigation is enabled, it prevents subsequent instructions from speculatively
/// executing past the input validation.
#[inline(always)]
pub(crate) fn speculation_barrier() {
    if const { SPECTRE_V1_ENABLED } {
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                // SAFETY: DSB NSH and ISB constraints limit speculative execution on this core. No
                // cross-core ordering is required here.
                unsafe { core::arch::asm!("dsb nsh", "isb", options(nostack, preserves_flags)) };
            },
            _ => unreachable!(),
        }
    }
}

/// When enabling Spectre-v1 mitigation, replace out-of-bounds indices with zero and constrain
/// speculative accesses.
///
/// The caller must verify the original index and ensure that retreating to the zeroth item does not
/// cross permission boundaries.
#[inline(always)]
pub(crate) fn mask_index_for_speculation(index: u64, len: u64) -> u64 {
    if const { !SPECTRE_V1_ENABLED } {
        return index;
    }
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            let masked;
            // SAFETY: CMP and CSEL establish data dependency. CSDB enforces speculative memory
            // access based on its result.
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
        },
        _ => {
            let _ = len;
            unreachable!()
        },
    }
}

/// Constrain pointer inference for memory access based on validation results. A non-zero `mismatch`
/// selects an address outside the translation window.
///
/// Must be called before branching on validation result. The caller is still responsible for
/// handling validation failure.
#[inline(always)]
pub(crate) fn mask_pointer_for_speculation<T>(pointer: *mut T, mismatch: u64) -> *mut T {
    if const { !SPECTRE_V1_ENABLED } {
        return pointer;
    }
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            let masked;
            // SAFETY: CSDB enforces memory access using the CSEL result. User address upper bound
            // lies between two translation windows.
            unsafe {
                core::arch::asm!(
                    "cmp {mismatch}, #0",
                    "csel {masked}, {pointer}, {invalid_address}, eq",
                    "hint #20",
                    mismatch = in(reg) mismatch,
                    pointer = in(reg) pointer,
                    invalid_address = in(reg) moa_boot::USER_STACK_TOP,
                    masked = lateout(reg) masked,
                    options(nostack),
                );
            }
            masked
        },
        _ => {
            let _ = mismatch;
            unreachable!()
        },
    }
}
