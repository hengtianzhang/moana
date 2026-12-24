// SPDX-License-Identifier: Apache-2.0
//! Exception comprehensive register and return status.

use crate::arch::{Pfr0, regs};

/// Condition flags saved in `SPSR_EL1`.
pub(super) const SPSR_NZCV: u64 = 0xf000_0000;
/// `SPSR_EL1.SS` controls the software step state upon return to user space.
pub(super) const SPSR_SS: u64 = 1 << 21;

/// `ESR_EL1.EC` is located at bits 31 to 26.
pub(super) const ESR_EC_SHIFT: u32 = 26;

/// Floating-point or advanced SIMD access trap.
pub(super) const ESR_EC_FP_ASIMD: u64 = 0x07;

/// Data abort from a lower exception level.
pub(super) const ESR_EC_LEL_DABT: u64 = 0x24;
/// Instruction abort from a lower exception level.
pub(super) const ESR_EC_LEL_IABT: u64 = 0x20;
/// Instruction address alignment exception.
pub(super) const ESR_EC_PC_ALIGN: u64 = 0x22;

cfg_select! {
    all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
        /// SVC from a lower exception level in `AArch64`.
        pub(super) const ESR_EC_LEL_SVC64: u32 = 0x15;
    },
    _ => {},
}

/// Execution is permitted only when the ARM architecture RAS `SError` reports an error that has
/// been corrected or not yet consumed.
#[inline]
pub(super) fn serror_can_resume() -> bool {
    const EC_SERROR: u64 = 0x2f;
    const ISS_IDS: u64 = 1 << 24;
    const FSC_SERROR: u64 = 0x11;
    const AET_UNCONSUMED: u64 = 0b010;
    const AET_CORRECTED: u64 = 0b110;

    let esr = regs::esr_el1();
    let aet = (esr >> 10) & 7;
    Pfr0::read().has_ras()
        && (esr >> ESR_EC_SHIFT) & 0x3f == EC_SERROR
        && esr & ISS_IDS == 0
        && esr & 0x3f == FSC_SERROR
        && matches!(aet, AET_UNCONSUMED | AET_CORRECTED)
}
