// SPDX-License-Identifier: Apache-2.0
//! Startup configuration used before entering EL1 from EL2.

/// The value representing EL2 in `CurrentEL`.
pub const CURRENT_EL_EL2: u64 = 2 << 2;

/// Enter `EL1h` and mask debug exceptions, `SError`, IRQ, and FIQ.
pub const PSR_EL1H_MASKED: u64 = 0xf << 6 | 0b0101;

/// Specify that `PSTATE.PAN` is preserved when entering EL1 exception.
pub const SCTLR_EL1_SPAN: u64 = 1 << 23;

/// Little-endian, disable EL2's MMU and cache, and set the architecture-required reserved bits.
pub const SCTLR_EL2_INITIAL: u64 =
    1 << 4 | 1 << 5 | 1 << 11 | 1 << 16 | 1 << 18 | 1 << 22 | 1 << 23 | 1 << 28 | 1 << 29;

/// For use by `naked_asm!`. The caller executes in little-endian mode at EL2 with MMU and data
/// cache disabled.
/// Use `x9` as a temporary. Assembly operands are `EL2_GICV3` and `EL2_SCTLR`.
#[doc(hidden)]
#[macro_export]
macro_rules! entry_setup_asm {
    () => {
        r"
        // EL1 uses `AArch64`, with stage 2 address translation disabled.
        mov x9, #(1 << 31)
        msr hcr_el2, x9
        // FP and SIMD are controlled by EL1. SVE access traps to EL2.
        mov x9, #0x33ff
        msr cptr_el2, x9
        // Allow EL1 access to physical counters and timers, clear virtual counter offset.
        mrs x9, cnthctl_el2
        orr x9, x9, #3
        msr cnthctl_el2, x9
        msr cntvoff_el2, xzr
        msr vttbr_el2, xzr
        // Allow EL1 access to all architecture PMU counters, disable EL2 PMU trap.
        mrs x9, id_aa64dfr0_el1
        ubfx x9, x9, #8, #4
        cbz x9, 99f
        cmp x9, #15
        b.eq 99f
        mrs x9, pmcr_el0
        ubfx x9, x9, #11, #5
        msr mdcr_el2, x9
    99: .if {EL2_GICV3}
        mrs x9, id_aa64pfr0_el1
        ubfx x9, x9, #24, #4
        cbnz x9, 97f
        mov x0, xzr
        msr daifset, #0xf
    98: wfe
        wfi
        b 98b
    97: mrs x9, icc_sre_el2
        orr x9, x9, #1
        orr x9, x9, #8
        msr icc_sre_el2, x9
        isb
        .endif
        ldr x9, ={EL2_SCTLR}
        msr sctlr_el2, x9
        "
    };
}
