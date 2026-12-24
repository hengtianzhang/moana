// SPDX-License-Identifier: Apache-2.0
//! Restore the hardware context of the selected thread and return to EL0.

use moa_uapi::MessageInfo;

use crate::arch::mmu;
use crate::config::KernelConfig;
use crate::kernel::KernelState;
use crate::object::Tcb;

cfg_select! {
    all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
        use super::frame::TrapFrame;

        // The barrier follows ERET and prevents out-of-order speculation execution after an
        // exception return.
        macro_rules! eret_to_user {
            () => {
                cfg_select! {
                    moa_harden_sls => "eret\ndsb nsh\nisb",
                    _ => "eret",
                }
            };
        }

        // x0 to x5 are prepared by each return entry. Here, the remaining
        // general-purpose registers are restored.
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
            // Restore registers from the context pointed by x2 to x5, where x3 is the TTBR0
            // parameter, and x4 points to the target thread's context.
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
            // The last pair of message words is fetched via TTBR1. ERET synchronizes the new ASID.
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
    // SAFETY: The selected thread exclusively accesses the register context, and before returning,
    // restores this core's extended state.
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

/// Return EL0 from the full context of the selected thread.
#[inline(always)]
pub(super) unsafe fn return_to_user<C: KernelConfig>(
    kernel: &mut KernelState,
    thread: *mut Tcb,
    ttbr: u64,
) -> ! {
    // SAFETY: The caller selected the thread. Exceptions stay masked on this core until ERET.
    let ttbr = unsafe { prepare_context::<C>(kernel, thread, ttbr) };
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: The return context of the selected thread is ready. This core masks
            // exceptions until ERET.
            unsafe { __return_to_user(&raw mut (*thread).frame, ttbr) }
        },
        _ => {
            let _ = (thread, ttbr);
            unreachable!()
        },
    }
}

/// After fast IPC handoff, return to the target thread. x0, x1 hold badge and message header, x2 to
/// x5 are loaded from `registers`, and the rest of the context is taken from
/// the selected target thread.
#[inline(always)]
pub(super) unsafe fn return_to_ipc<C: KernelConfig>(
    kernel: &mut KernelState,
    thread: *mut Tcb,
    badge: u64,
    info: MessageInfo,
    ttbr: u64,
    registers: *const Tcb,
) -> ! {
    // SAFETY: The caller selected the thread. Exceptions stay masked on this core until ERET.
    let ttbr = unsafe { prepare_context::<C>(kernel, thread, ttbr) };
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: This core committed IPC and selected the receiver.
            // Exceptions stay masked until ERET.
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

/// Return to the same EL0 thread that was interrupted, with its stack, TLS, exception return
/// registers, debugging, and FP states still preserved in hardware.
#[inline(always)]
pub(super) unsafe fn return_to_current(current: *mut Tcb) -> ! {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: The caller guarantees returning to the original thread, and the
            // general-purpose registers in context contain modifications
            // from the current entry point.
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

/// After writing back the updated SPSR, continue the current thread's single-step execution.
#[inline(always)]
pub(super) unsafe fn return_to_stepping_thread(current: *mut Tcb) -> ! {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: This exception only updates the step-state. Other user
            // states remain in hardware.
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
