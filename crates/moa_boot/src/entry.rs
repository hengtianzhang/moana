// SPDX-License-Identifier: Apache-2.0
//! 从 EL2 进入 EL1 前使用的启动配置。

/// `CurrentEL` 中表示 EL2 的值。
pub const CURRENT_EL_EL2: u64 = 2 << 2;

/// 进入 `EL1h` 并屏蔽调试异常、SError、IRQ 和 FIQ。
pub const PSR_EL1H_MASKED: u64 = 0xf << 6 | 0b0101;

/// 指定进入 EL1 异常时保留 `PSTATE.PAN`。
pub const SCTLR_EL1_SPAN: u64 = 1 << 23;

/// 小端，关闭 EL2 的 MMU 和缓存，并置位架构要求的保留位。
pub const SCTLR_EL2_INITIAL: u64 =
    1 << 4 | 1 << 5 | 1 << 11 | 1 << 16 | 1 << 18 | 1 << 22 | 1 << 23 | 1 << 28 | 1 << 29;

/// 供 `naked_asm!` 使用。调用方在 EL2 以小端模式执行，MMU 和数据缓存已关闭。
/// 使用 `x9` 暂存，汇编操作数为 `EL2_GICV3` 和 `EL2_SCTLR`。
#[doc(hidden)]
#[macro_export]
macro_rules! entry_setup_asm {
    () => {
        r"
        // EL1 使用 AArch64，关闭阶段 2 地址翻译。
        mov x9, #(1 << 31)
        msr hcr_el2, x9
        // FP 和 SIMD 由 EL1 控制，SVE 访问陷入 EL2。
        mov x9, #0x33ff
        msr cptr_el2, x9
        // 允许 EL1 访问物理计数器和定时器，清零虚拟计数器偏移。
        mrs x9, cnthctl_el2
        orr x9, x9, #3
        msr cnthctl_el2, x9
        msr cntvoff_el2, xzr
        msr vttbr_el2, xzr
        // 允许 EL1 访问全部架构 PMU 计数器，关闭 EL2 的 PMU 陷入。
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
