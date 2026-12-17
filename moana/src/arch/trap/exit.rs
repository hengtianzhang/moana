// SPDX-License-Identifier: Apache-2.0
//! 恢复选中线程的硬件现场并返回 EL0。

use moa_uapi::MessageInfo;

use crate::arch::mmu;
use crate::config::KernelConfig;
use crate::kernel::KernelState;
use crate::object::Tcb;

cfg_select! {
    all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
        use super::frame::TrapFrame;

        // 屏障紧跟 ERET，阻断沿异常返回指令之后的顺序推测执行。
        macro_rules! eret_to_user {
            () => {
                cfg_select! {
                    moa_harden_sls => "eret\ndsb nsh\nisb",
                    _ => "eret",
                }
            };
        }

        // x0 至 x5 由各返回入口准备，此处恢复其余通用寄存器。
        macro_rules! restore_x6_to_x29 {
            () => {
                r"
                ldp x6,  x7,  [sp, #16 * 3]
                ldp x8,  x9,  [sp, #16 * 4]
                ldp x10, x11, [sp, #16 * 5]
                ldp x12, x13, [sp, #16 * 6]
                ldp x14, x15, [sp, #16 * 7]
                ldp x16, x17, [sp, #16 * 8]
                ldp x18, x19, [sp, #16 * 9]
                ldp x20, x21, [sp, #16 * 10]
                ldp x22, x23, [sp, #16 * 11]
                ldp x24, x25, [sp, #16 * 12]
                ldp x26, x27, [sp, #16 * 13]
                ldp x28, x29, [sp, #16 * 14]
                "
            };
        }

        unsafe extern "C" {
            fn __return_to_user(frame: *mut TrapFrame, ttbr: u64) -> !;

            fn __return_to_ipc(
                badge: u64,
                info: MessageInfo,
                registers: *const TrapFrame,
                ttbr: u64,
                frame: *mut TrapFrame,
            ) -> !;
        }

        core::arch::global_asm!(r#"
        .pushsection ".trap.text", "ax"
        .global __return_to_user
        .hidden __return_to_user
        .type __return_to_user, @function
        __return_to_user:
            mov x3, x1
            mov x2, x0
            mov x4, x0
            ldp x0, x1, [x2]

        .global __return_to_ipc
        .hidden __return_to_ipc
        .type __return_to_ipc, @function
        __return_to_ipc:
            // 从 x2 指向的现场恢复 x2 至 x5，x3 为 TTBR0 参数，x4 指向目标线程现场。
            mov sp, x4
            ldp x30, x9, [sp, #{LR}]
            ldp x10, x11, [sp, #{ELR_EL1}]
            ldp x12, x13, [sp, #{TPIDR_EL0}]
            msr sp_el0, x9
            msr elr_el1, x10
            msr spsr_el1, x11
            msr tpidr_el0, x12
            msr tpidrro_el0, x13
            ldp x4, x5, [x2, #16 * 2]
            "#,
            restore_x6_to_x29!(),
            r#"
            // 最后一对消息字通过 TTBR1 读取。ERET 同步新 ASID。
            tbnz x3, #{KEEP_VSPACE_BIT}, 2f
            msr ttbr0_el1, x3
        2:
            ldp x2, x3, [x2, #16 * 1]
            "#,
            eret_to_user!(),
            r#"
        .size __return_to_ipc, . - __return_to_ipc
        .size __return_to_user, . - __return_to_user

            .popsection
            "#,

            LR = const TrapFrame::LR,
            ELR_EL1 = const TrapFrame::PC,
            TPIDR_EL0 = const TrapFrame::TPIDR_EL0,
            KEEP_VSPACE_BIT = const mmu::KEEP_VSPACE.trailing_zeros(),
        );
    },
    _ => {},
}

#[inline(always)]
unsafe fn prepare_context<C: KernelConfig>(
    kernel: &mut KernelState,
    thread: *mut Tcb,
    ttbr: u64,
) -> u64 {
    let context = &mut kernel.context;
    // SAFETY: 被选中线程独占寄存器现场，返回前恢复本核扩展状态。
    unsafe {
        context.fp.restore(thread);
        context.debug.restore(thread);
        if C::CPU_CAP.has_pmuv3 {
            context.pmu.restore(thread);
        }
    }
    if context.active_mmu == ttbr {
        mmu::KEEP_VSPACE
    } else {
        kernel.errata.harden_branch_predictor::<C>();
        context.active_mmu = ttbr;
        ttbr
    }
}

/// 从已选中线程的完整现场返回 EL0。
#[inline(always)]
pub(super) unsafe fn return_to_user<C: KernelConfig>(
    kernel: &mut KernelState,
    thread: *mut Tcb,
    ttbr: u64,
) -> ! {
    // SAFETY: 调用者已选中线程，本核屏蔽异常直至 ERET。
    let ttbr = unsafe { prepare_context::<C>(kernel, thread, ttbr) };
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: 被选中线程的返回现场已就绪，本核屏蔽异常直至 ERET。
            unsafe { __return_to_user(&raw mut (*thread).frame, ttbr) }
        },
        _ => {
            let _ = (thread, ttbr);
            unreachable!()
        },
    }
}

/// 快速 IPC 交接后返回目标线程。x0、x1 取 badge 和消息头，
/// x2 至 x5 取自 `registers`，其余现场取自已选中的目标线程。
#[inline(always)]
pub(super) unsafe fn return_to_ipc<C: KernelConfig>(
    kernel: &mut KernelState,
    thread: *mut Tcb,
    badge: u64,
    info: MessageInfo,
    ttbr: u64,
    registers: *const Tcb,
) -> ! {
    // SAFETY: 调用者已选中线程，本核屏蔽异常直至 ERET。
    let ttbr = unsafe { prepare_context::<C>(kernel, thread, ttbr) };
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: 本核已提交 IPC 并选中接收线程，直至 ERET 都屏蔽异常。
            unsafe {
                __return_to_ipc(
                    badge,
                    info,
                    &raw const (*registers).frame,
                    ttbr,
                    &raw mut (*thread).frame,
                )
            }
        },
        _ => {
            let _ = (thread, badge, info, ttbr, registers);
            unreachable!()
        },
    }
}

/// 返回被打断的同一 EL0 线程，其栈、TLS、异常返回寄存器、调试及 FP 状态仍在硬件中。
#[inline(always)]
pub(super) unsafe fn return_to_current(current: *mut Tcb) -> ! {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: 调用方保证返回原线程，现场中的通用寄存器包含本次入口的修改。
            unsafe {
                core::arch::asm!(
                    "mov sp, {frame}",
                    "ldr x30, [sp, #{LR}]",
                    "ldp x0, x1, [sp]",
                    "ldp x4, x5, [sp, #16 * 2]",
                    restore_x6_to_x29!(),
                    "ldp x2, x3, [sp, #16 * 1]",
                    eret_to_user!(),
                    frame = in(reg) &raw mut (*current).frame,
                    LR = const TrapFrame::LR,
                    options(noreturn),
                )
            }
        },
        _ => {
            let _ = current;
            unreachable!()
        },
    }
}

/// 写回更新过的 SPSR 后，继续当前线程的单步执行。
#[inline(always)]
pub(super) unsafe fn return_to_stepping_thread(current: *mut Tcb) -> ! {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: 此次异常仅更新了单步状态，其余用户状态仍保留在硬件中。
            unsafe {
                let spsr = (*current).frame.user.spsr;
                core::arch::asm!("msr spsr_el1, {}", in(reg) spsr, options(nostack, preserves_flags));
                return_to_current(current);
            }
        },
        _ => {
            let _ = current;
            unreachable!()
        },
    }
}
