// SPDX-License-Identifier: Apache-2.0
//! `AArch64` user register context layout.

use core::mem;

use crate::MessageInfo;

/// `AArch64` user register context.
///
/// TCB operations index the context in 64-bit words. Words 0–30 hold x0–x30. Words 31–33 hold SP,
/// PC and SPSR. Word 34 is reserved. Words 35 and 36 hold `TPIDR_EL0` and `TPIDRRO_EL0`.
/// Floating-point and SIMD context are described by [`UserFpContext`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct UserContext {
    /// General-purpose registers x0–x30, stored in order of index.
    pub x: [u64; 31],
    /// User stack pointer.
    pub sp: u64,
    /// Address of the instruction to resume execution.
    pub pc: u64,
    /// Saved processor state.
    pub spsr: u64,
    /// Reserved word holding the faulting instruction address.
    reserved: u64,
    /// Thread pointer used as the TLS base. EL0 can read and write it.
    pub tpidr_el0: u64,
    /// EL0 has a read-only custom value, initialized to zero, which can be set via the register
    /// interface of the target TCB.
    pub tpidrro_el0: u64,
}

impl UserContext {
    /// The number of context words covered by TCB register read/write, including slot 34.
    pub const WORDS: u64 = (size_of::<Self>() / size_of::<u64>()) as u64;
    /// Byte offset of reserved word 34.
    pub const RESERVED_OFFSET: usize = mem::offset_of!(Self, reserved);

    /// Zero-initialized register storage.
    pub const ZERO: Self =
        Self { x: [0; 31], sp: 0, pc: 0, spsr: 0, reserved: 0, tpidr_el0: 0, tpidrro_el0: 0 };
}

const _: () = {
    assert!(UserContext::WORDS <= MessageInfo::MAX_MRS);
    assert!(UserContext::RESERVED_OFFSET == 272);
    assert!(mem::offset_of!(UserContext, tpidr_el0) == 280);
    assert!(mem::offset_of!(UserContext, tpidrro_el0) == 288);
    assert!(size_of::<UserContext>() == 296);
};

/// `AArch64` user space floating-point and SIMD register context.
///
/// Each of Q0–Q31 occupies two 64-bit words, with the lower word coming first. The low 32 bits of
/// word 64 are FPSR, and the upper 32 bits are FPCR.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[repr(C, align(16))]
pub struct UserFpContext {
    /// The 128-bit registers Q0–Q31 in ascending order.
    pub registers: [u128; 32],
    /// Floating-point status register.
    pub fpsr: u32,
    /// Floating-point control register.
    pub fpcr: u32,
}

impl UserFpContext {
    /// Number of 64-bit words occupied by Q0–Q31, FPSR and FPCR.
    pub const WORDS: u64 =
        ((mem::offset_of!(Self, fpcr) + size_of::<u32>()) / size_of::<u64>()) as u64;

    /// Zero-initialized floating-point and SIMD register storage.
    pub const ZERO: Self = Self { registers: [0; 32], fpsr: 0, fpcr: 0 };
}

const _: () = {
    assert!(mem::offset_of!(UserFpContext, registers) == 0);
    assert!(mem::offset_of!(UserFpContext, fpsr) == 512);
    assert!(mem::offset_of!(UserFpContext, fpcr) == 516);
    assert!(UserFpContext::WORDS == 65);
    assert!(UserFpContext::WORDS <= MessageInfo::MAX_MRS);
    assert!(size_of::<UserFpContext>() == 528);
};
