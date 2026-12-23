// SPDX-License-Identifier: Apache-2.0
//! 运行期物理恢复入口。本核栈、内核映像、恢复恒等页表须保留在 RAM 中。

use moa_uapi::PhysAddr;

use crate::arch::mmu::root_tcr;
use crate::config::{KernelConfig, SuspendMethod};

/// 恢复 MMU 的固定配置和挂起时的内核栈指针。
#[repr(C)]
#[derive(Debug)]
pub(crate) struct Resume {
    /// 内核分配的恢复恒等映射根表物理地址。
    idmap: u64,
    tcr: u64,
    ttbr1: u64,
    sctlr: u64,
    stack: u64,
}

impl Resume {
    pub(super) const fn new() -> Self {
        Self { idmap: 0, tcr: 0, ttbr1: 0, sctlr: 0, stack: 0 }
    }

    /// 内核页表安装后，记录掉电恢复时要重建的固定 EL1 配置。
    #[moa_sec_macros::init]
    pub(crate) fn init<C: KernelConfig>(&mut self, idmap: PhysAddr) {
        self.idmap = idmap.value();
        self.tcr = root_tcr::<C>();
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                // SAFETY: 本核 TTBR1 已安装，恢复现场位于内核映射内。
                unsafe {
                    core::arch::asm!(
                        "mrs {ttbr1}, ttbr1_el1", "mrs {sctlr}, sctlr_el1",
                        ttbr1 = out(reg) self.ttbr1,
                        sctlr = out(reg) self.sctlr, options(nomem, nostack, preserves_flags),
                    );
                    // 物理入口在启用数据缓存前读取固定配置。
                    let start = ptr::from_ref(self).addr() as u64;
                    arch::clean_data::<C, false>(start, start + offset_of!(Self, stack) as u64);
                }
            },
            _ => unreachable!(),
        }
    }
}

pub(super) unsafe fn transition<C: KernelConfig>(
    context: &mut Resume,
    entry: PhysAddr,
    method: Option<SuspendMethod>,
) -> i32 {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use moa_boot::{PsciConduit, PsciFunction};

            let (op, arg1, arg2) = match method {
                None => (PsciFunction::Off, 0, 0),
                Some(SuspendMethod::System) => (PsciFunction::SystemSuspend, entry.value(), 0),
                Some(SuspendMethod::Cpu(parameter)) => {
                    (PsciFunction::Suspend, u64::from(parameter), entry.value())
                },
            };
            // SAFETY: 调用方已保存恢复现场，本核独占这些寄存器。
            unsafe {
                match C::PSCI_CONDUIT {
                    PsciConduit::Hvc => enter::<true>(u64::from(op.value()), arg1, arg2, context),
                    PsciConduit::Smc => enter::<false>(u64::from(op.value()), arg1, arg2, context),
                }
            }
        },
        _ => {
            let _ = (context, entry, method, C::PSCI_CONDUIT);
            unreachable!()
        },
    }
}

cfg_select! {
    all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
        use core::mem::offset_of;
        use core::ptr;

        use moa_boot::{CURRENT_EL_EL2, MAIR_ATTR, PSR_EL1H_MASKED, SCTLR_EL2_INITIAL, TCR_EPD0};

        use crate::arch;
        use crate::config::IrqchipConfig;
        use crate::kernel::{KERNEL, KernelState};

        /// 原内核栈上跨越掉电保存的寄存器，每对对应一条 STP 和 LDP。
        #[repr(C, align(16))]
        struct ResumeFrame {
            x19_x20: [u64; 2],
            x21_x22: [u64; 2],
            x23_x24: [u64; 2],
            x25_x26: [u64; 2],
            x27_x28: [u64; 2],
            x29_x30: [u64; 2],
            ttbr0_vbar: [u64; 2],
            tpidr_cntkctl: [u64; 2],
            cpacr_mdscr: [u64; 2],
        }

        const _: () = {
            // 首对通用寄存器在调整 SP 的同一条指令中存取。
            assert!(offset_of!(ResumeFrame, x19_x20) == 0);
            // TTBR1 和 SCTLR 通过同一条 LDP 恢复。
            assert!(offset_of!(Resume, sctlr) == offset_of!(Resume, ttbr1) + size_of::<u64>());
        };

        /// 现场跨越 CPU reset，按 AAPCS64 保存调用者要求保留的通用寄存器。
        /// 直接返回保留固件状态码，经物理入口恢复则返回 1。
        #[unsafe(naked)]
        unsafe extern "C" fn enter<const HVC: bool>(
            _op: u64,
            _arg1: u64,
            _arg2: u64,
            _va: *mut Resume,
        ) -> i32 {
            core::arch::naked_asm!(
                r"
                stp x19, x20, [sp, #-{FRAME_BYTES}]!
                stp x21, x22, [sp, #{X21}]
                stp x23, x24, [sp, #{X23}]
                stp x25, x26, [sp, #{X25}]
                stp x27, x28, [sp, #{X27}]
                stp x29, x30, [sp, #{X29}]
                mrs x9, ttbr0_el1
                mrs x10, vbar_el1
                stp x9, x10, [sp, #{TTBR0}]
                mrs x9, tpidr_el1
                mrs x10, cntkctl_el1
                stp x9, x10, [sp, #{TPIDR}]
                mrs x9, cpacr_el1
                mrs x10, mdscr_el1
                stp x9, x10, [sp, #{CPACR}]
                mov x9, sp
                str x9, [x3, #{STACK}]
                // PSCI 负责在下电前清理相关缓存，调用前提交内核现场。
                dsb sy
                mov x3, xzr
                mov x4, xzr
                mov x5, xzr
                mov x6, xzr
                mov x7, xzr
                .if {HVC}
                hvc #0
                .else
                smc #0
                .endif
                // SMCCC 保留 x19 至 x30，固件直接返回时只需收回栈帧。
                add sp, sp, #{FRAME_BYTES}
                ret
            ",
                HVC = const HVC as u8,
                FRAME_BYTES = const size_of::<ResumeFrame>(),
                X21 = const offset_of!(ResumeFrame, x21_x22),
                X23 = const offset_of!(ResumeFrame, x23_x24),
                X25 = const offset_of!(ResumeFrame, x25_x26),
                X27 = const offset_of!(ResumeFrame, x27_x28),
                X29 = const offset_of!(ResumeFrame, x29_x30),
                TTBR0 = const offset_of!(ResumeFrame, ttbr0_vbar),
                TPIDR = const offset_of!(ResumeFrame, tpidr_cntkctl),
                CPACR = const offset_of!(ResumeFrame, cpacr_mdscr),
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
                    cmp x9, #{CURRENT_EL_EL2}
                    b.ne 3f
                    ",
                    moa_boot::entry_setup_asm!(),
                    r"
                    ldr x9, [x0, #{SCTLR}]
                    bic x9, x9, #1
                    bic x9, x9, #4
                    bic x9, x9, #(1 << 12)
                    msr sctlr_el1, x9
                    mov x9, #{PSR_EL1H_MASKED}
                    msr spsr_el2, x9
                    adr x9, 3f
                    msr elr_el2, x9
                    eret
                    ",
                    r"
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
                    ldr x10, 5f
                    isb
                    tlbi vmalle1
                    ic iallu
                    dsb sy
                    isb
                    msr sctlr_el1, x14
                    isb
                    br x10
                    ",
                    r"
                    // 启用 MMU 后跳到链接虚址。固件在各核不同的物理地址执行同一镜像。
                    .balign 8
                5:  .quad 6f
                // 通过内核虚址读取栈指针，x12 保留 TCR。
                6:  adrp x9, {context} + {STACK_OFFSET}
                    ldr x9, [x9, :lo12:({context} + {STACK_OFFSET})]
                    mov sp, x9
                    orr x11, x12, #{TCR_EPD0}
                    msr tcr_el1, x11
                    isb
                    tlbi vmalle1
                    dsb nsh
                    isb
                    ldp x9, x10, [sp, #{TTBR0}]
                    msr ttbr0_el1, x9
                    msr vbar_el1, x10
                    .if {PAN}
                    .arch_extension pan
                    msr pan, #1
                    .endif
                    isb
                    msr tcr_el1, x12
                    ldp x9, x10, [sp, #{TPIDR}]
                    msr tpidr_el1, x9
                    msr cntkctl_el1, x10
                    ldp x9, x10, [sp, #{CPACR}]
                    msr cpacr_el1, x9
                    msr mdscr_el1, x10
                    msr cntv_ctl_el0, xzr
                    isb
                    mov x0, #1
                    ldp x21, x22, [sp, #{X21}]
                    ldp x23, x24, [sp, #{X23}]
                    ldp x25, x26, [sp, #{X25}]
                    ldp x27, x28, [sp, #{X27}]
                    ldp x29, x30, [sp, #{X29}]
                    ldp x19, x20, [sp], #{FRAME_BYTES}
                    ret
                ",
                    context = sym KERNEL,
                    RESUME_OFFSET = const offset_of!(KernelState, power.resume),
                    FRAME_BYTES = const size_of::<ResumeFrame>(),
                    X21 = const offset_of!(ResumeFrame, x21_x22),
                    X23 = const offset_of!(ResumeFrame, x23_x24),
                    X25 = const offset_of!(ResumeFrame, x25_x26),
                    X27 = const offset_of!(ResumeFrame, x27_x28),
                    X29 = const offset_of!(ResumeFrame, x29_x30),
                    TTBR0 = const offset_of!(ResumeFrame, ttbr0_vbar),
                    TPIDR = const offset_of!(ResumeFrame, tpidr_cntkctl),
                    CPACR = const offset_of!(ResumeFrame, cpacr_mdscr),
                    CURRENT_EL_EL2 = const CURRENT_EL_EL2,
                    PSR_EL1H_MASKED = const PSR_EL1H_MASKED,
                    EL2_SCTLR = const SCTLR_EL2_INITIAL,
                    EL2_GICV3 = const matches!(<$config>::IRQCHIP, IrqchipConfig::GicV3(_)) as u8,
                    MAIR_ATTR = const MAIR_ATTR,
                    TCR_EPD0 = const TCR_EPD0,
                    PAN = const <$config>::CPU_CAP.has_pan as u8,
                    TTBR1 = const offset_of!(Resume, ttbr1),
                    SCTLR = const offset_of!(Resume, sctlr),
                    STACK_OFFSET = const offset_of!(KernelState, power.resume.stack),
                )
            };
        }
    },
    _ => {},
}

/// 固件在最高可用的非安全异常级进入，通过 PC 相对寻址取得本核恢复现场。
///
/// # Safety
/// 固件须在本核以小端模式进入物理入口，当前异常级的 MMU 和数据缓存已关闭。
/// 内核映像、恒等页表和挂起时保存的现场须仍然有效。
#[doc(hidden)]
#[moa_sec_macros::naked]
pub unsafe extern "C" fn __resume<C: KernelConfig>() -> ! {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            resume_asm!(C)
        },
        _ => unreachable!("cannot resume {} on this target", core::any::type_name::<C>()),
    }
}
