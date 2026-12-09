// SPDX-License-Identifier: Apache-2.0
//! 运行期物理恢复入口。本核栈、内核映像、恢复恒等页表须保留在 RAM 中。

use moa_boot::PsciFunction;
use moa_uapi::PhysAddr;

use crate::config::KernelConfig;

/// 物理入口启用 MMU 前需要的五个字，其余现场保存在原内核栈中。
#[repr(C)]
#[derive(Debug)]
pub(crate) struct Resume {
    /// 内核分配的恢复恒等映射根表物理地址。
    pub(crate) idmap: u64,
    tcr: u64,
    ttbr1: u64,
    sctlr: u64,
    stack: u64,
}

impl Resume {
    pub(super) const fn new() -> Self {
        Self { idmap: 0, tcr: 0, ttbr1: 0, sctlr: 0, stack: 0 }
    }
}

pub(super) unsafe fn transition<C: KernelConfig>(
    context: &mut Resume,
    entry: PhysAddr,
    op: PsciFunction,
    state: u32,
) -> i32 {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use moa_boot::PsciConduit;

            // SAFETY: 调用方已保存恢复现场，本核独占这些寄存器。
            unsafe {
                enter(
                    u64::from(op.value()),
                    u64::from(state),
                    if op == PsciFunction::Suspend { entry.value() } else { 0 },
                    0,
                    u64::from(C::PSCI_CONDUIT == PsciConduit::Hvc),
                    context,
                )
            }
        }
        _ => { let _ = (context, entry, op, state, C::PSCI_CONDUIT); unreachable!() }
    }
}

cfg_select! {
    all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
        use core::mem::offset_of;

        use moa_boot::MAIR_ATTR;

        use crate::config::IrqchipConfig;
        use crate::kernel::{KERNEL, KernelState};

        // TTBR1 和 SCTLR 由同一条 STP 保存、同一条 LDP 恢复。
        const _: () =
            assert!(offset_of!(Resume, sctlr) == offset_of!(Resume, ttbr1) + size_of::<u64>());

        /// 现场跨越 CPU reset，按 AAPCS64 保存调用者要求保留的通用寄存器。
        /// 直接返回保留固件状态码，经物理入口恢复则返回 1。
        #[unsafe(naked)]
        unsafe extern "C" fn enter(
            _op: u64,
            _state: u64,
            _entry: u64,
            _context: u64,
            _hvc: u64,
            _va: *mut Resume,
        ) -> i32 {
            core::arch::naked_asm!(
                r"
                stp x19, x20, [sp, #-160]!
                stp x21, x22, [sp, #16]
                stp x23, x24, [sp, #32]
                stp x25, x26, [sp, #48]
                stp x27, x28, [sp, #64]
                stp x29, x30, [sp, #80]
                mrs x9, ttbr0_el1
                mrs x10, vbar_el1
                stp x9, x10, [sp, #96]
                mrs x9, tpidr_el1
                mrs x10, cntkctl_el1
                stp x9, x10, [sp, #112]
                mrs x9, cpacr_el1
                mrs x10, mdscr_el1
                stp x9, x10, [sp, #128]
                mrs x9, tpidrro_el0
                str x9, [sp, #144]
                mrs x9, tcr_el1
                str x9, [x5, #{TCR}]
                mrs x9, ttbr1_el1
                mrs x10, sctlr_el1
                stp x9, x10, [x5, #{TTBR1}]
                mov x9, sp
                str x9, [x5, #{STACK}]
                // PSCI 负责在下电前清理相关缓存，调用前提交内核现场。
                dsb sy
                mov x8, x4
                mov x4, xzr
                mov x5, xzr
                mov x6, xzr
                mov x7, xzr
                cbnz x8, 2f
                smc #0
                b 3f
            2:  hvc #0
            // SMCCC 保留 x19 至 x30，固件直接返回时只需收回栈帧。
            3:  add sp, sp, #160
                ret
            ",
                TCR = const offset_of!(Resume, tcr),
                TTBR1 = const offset_of!(Resume, ttbr1),
                STACK = const offset_of!(Resume, stack),
            );
        }

        macro_rules! resume_asm {
            ($config:ty) => {
                core::arch::naked_asm!(
                    r"
                    msr daifset, #0xf
                    adrp x0, {context} + {RESUME_OFFSET}
                    add x0, x0, :lo12:({context} + {RESUME_OFFSET})
                    mrs x9, CurrentEL
                    cmp x9, #8
                    b.ne 3f
                    mov x9, #(1 << 31)
                    msr hcr_el2, x9
                    mov x9, #0x33ff
                    msr cptr_el2, x9
                    mrs x9, cnthctl_el2
                    orr x9, x9, #3
                    msr cnthctl_el2, x9
                    msr cntvoff_el2, xzr
                    msr vttbr_el2, xzr
                    ldr x9, [x0, #{SCTLR}]
                    bic x9, x9, #1
                    bic x9, x9, #4
                    bic x9, x9, #(1 << 12)
                    msr sctlr_el1, x9
                    .if {GICV3}
                    mrs x9, icc_sre_el2
                    orr x9, x9, #1
                    orr x9, x9, #8
                    msr icc_sre_el2, x9
                    isb
                    .endif
                    mov x9, #0x3c5
                    msr spsr_el2, x9
                    adr x9, 3f
                    msr elr_el2, x9
                    eret
                3:  msr spsel, #1
                    mrs x9, id_aa64dfr0_el1
                    ubfx x9, x9, #8, #4
                    cbz x9, 4f
                    cmp x9, #15
                    b.eq 4f
                    msr pmuserenr_el0, xzr
                4:
                    ldp x11, x12, [x0]
                    msr ttbr0_el1, x11
                    ldr x11, ={MAIR_ATTR}
                    msr mair_el1, x11
                    msr tcr_el1, x12
                    ldp x13, x14, [x0, #{TTBR1}]
                    msr ttbr1_el1, x13
                    ldr x9, [x0, #{STACK}]
                    ldr x10, 5f
                    isb
                    tlbi vmalle1
                    ic iallu
                    dsb sy
                    isb
                    msr sctlr_el1, x14
                    isb
                    br x10
                    // 启用 MMU 后跳到链接虚址。固件在各核不同的物理地址执行同一镜像。
                    .balign 8
                5:  .quad 6f
                // 来自恒等映射入口，x9 为原内核栈，x12 保留 TCR。
                6:  mov sp, x9
                    orr x11, x12, #(1 << 7)
                    msr tcr_el1, x11
                    isb
                    tlbi vmalle1
                    dsb nsh
                    isb
                    ldp x9, x10, [sp, #96]
                    msr ttbr0_el1, x9
                    msr vbar_el1, x10
                    isb
                    msr tcr_el1, x12
                    ldp x9, x10, [sp, #112]
                    msr tpidr_el1, x9
                    msr cntkctl_el1, x10
                    ldp x9, x10, [sp, #128]
                    msr cpacr_el1, x9
                    msr mdscr_el1, x10
                    ldr x9, [sp, #144]
                    msr tpidrro_el0, x9
                    msr cntv_ctl_el0, xzr
                    isb
                    mov x0, #1
                    ldp x21, x22, [sp, #16]
                    ldp x23, x24, [sp, #32]
                    ldp x25, x26, [sp, #48]
                    ldp x27, x28, [sp, #64]
                    ldp x29, x30, [sp, #80]
                    ldp x19, x20, [sp], #160
                    ret
                ",
                    context = sym KERNEL,
                    RESUME_OFFSET = const offset_of!(KernelState, power.resume),
                    GICV3 = const matches!(<$config>::IRQCHIP, IrqchipConfig::GicV3(_)) as u8,
                    MAIR_ATTR = const MAIR_ATTR,
                    TTBR1 = const offset_of!(Resume, ttbr1),
                    SCTLR = const offset_of!(Resume, sctlr),
                    STACK = const offset_of!(Resume, stack),
                )
            };
        }
    }
    _ => {}
}

/// 固件在最高可用的非安全异常级进入，通过 PC 相对寻址取得本核恢复现场。
///
/// # Safety
/// 固件须在本核进入物理入口，内核映像、恒等页表和挂起时保存的现场须仍然有效。
#[doc(hidden)]
#[moa_sec_macros::naked]
pub unsafe extern "C" fn __resume<C: KernelConfig>() -> ! {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            resume_asm!(C)
        }
        _ => unreachable!("cannot resume {} on this target", core::any::type_name::<C>()),
    }
}
