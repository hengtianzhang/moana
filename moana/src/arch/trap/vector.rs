// SPDX-License-Identifier: Apache-2.0
//! `AArch64` EL1 exception vectors. The kernel entry must set `VBAR_EL1` to the address of
//! `vector`. Before entering EL0, `SP_EL1` must point to a `TrapFrame` that is exclusively owned by
//! the current thread and 16-byte aligned. `EL1h` synchronous exceptions and `SError` cause this
//! core to halt; `EL1h` IRQs occur only from idle.

use super::{dispatch, fault, syscall};
use crate::arch::ErrataState;
use crate::config::KernelConfig;

cfg_select! {
    all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
        use core::mem::offset_of;

        use moa_uapi::Syscall;

        use super::frame::TrapFrame;
        use super::status;
        use crate::arch;
        use crate::kernel::{KERNEL, KernelState};
        use crate::object::Tcb;

        macro_rules! kernel_stack {
            () => {
                r"
                adrp x19, __stack_top
                add  sp, x19, :lo12:__stack_top
                "
            };
        }

        macro_rules! kernel_enter {
            () => {
                r"
                // Store thread TrapFrame
                stp x0,  x1,  [sp, #16 * 0]
                stp x2,  x3,  [sp, #16 * 1]
                stp x4,  x5,  [sp, #16 * 2]
                stp x6,  x7,  [sp, #16 * 3]
                stp x8,  x9,  [sp, #16 * 4]
                stp x10, x11, [sp, #16 * 5]
                stp x12, x13, [sp, #16 * 6]
                stp x14, x15, [sp, #16 * 7]
                stp x16, x17, [sp, #16 * 8]
                stp x18, x19, [sp, #16 * 9]
                stp x20, x21, [sp, #16 * 10]
                stp x22, x23, [sp, #16 * 11]
                stp x24, x25, [sp, #16 * 12]
                stp x26, x27, [sp, #16 * 13]
                stp x28, x29, [sp, #16 * 14]

                // Store thread SPSR, LR, and SP
                mrs x21, sp_el0
                mrs x22, elr_el1
                mrs x23, spsr_el1
                stp x30, x21, [sp, #{LR}]
                stp x22, x23, [sp, #{ELR_EL1}]

                mrs x21, tpidr_el0
                str x21, [sp, #{TPIDR_EL0}]
                "
            };
        }

        macro_rules! harden_bhb {
            () => {
                r"
                // User registers have been saved, so x21 can be used to check
                // WA3 and execute the loop.
                adrp x21, {kernel} + {WA3_OFFSET}
                ldrb w21, [x21, :lo12:({kernel} + {WA3_OFFSET})]
                cbnz w21, 5f
                mov w21, #8
            3:
                b . + 4
                subs w21, w21, #1
                b.ne 3b
                dsb nsh
                isb
                "
            };
        }

        macro_rules! dispatch_el0_sync {
            ($switch_stack:expr) => {
                concat!(
                    r"
                    mrs x25, esr_el1
                    lsr w24, w25, #{ESR_EC_SHIFT}
                    cmp w24, #{ESR_EC_LEL_SVC64}
                    b.ne {user_exception}
                    ",
                    $switch_stack,
                    r"
                    cmp x8, #{SYSCALL_CALL}
                    b.eq {handle_call}
                    ",
                )
            };
        }

        macro_rules! kernel_ventry {
            () => {
                concat!(
                    r#"
                    .macro switch_stack
                    "#,
                    kernel_stack!(),
                    r#"
                    .endm

                    .macro save_user_frame
                    "#,
                    kernel_enter!(),
                    r#"
                    .endm

                    .macro enter_el1_irq
                        mov x0, xzr
                        switch_stack
                    .endm

                    .macro enter_el0_sync
                        save_user_frame
                    "#,
                    dispatch_el0_sync!("switch_stack\n"),
                    r#"
                    .endm

                    .macro enter_el0_irq
                        save_user_frame
                        sub x0, sp, #{TCB_FRAME}
                        switch_stack
                    .endm

                    .macro kernel_ventry target, prologue
                2:
                        .ifnb \prologue
                            \prologue
                        .endif
                        b \target
                        .org 2b + 128
                    .endm
                    "#,
                )
            };
        }

        #[moa_sec_macros::naked]
        #[moa_sec_macros::trap_head]
        pub(crate) unsafe extern "C" fn vector<C: KernelConfig>() -> ! {
            core::arch::naked_asm!(
            kernel_ventry!(),
            // Exception vector table
            //
            // The AArch64 vector table is arranged in 4 groups × 4 entries, each entry occupying
            // 128 bytes: [0] EL1t — uses SP_EL0 for EL1, which this kernel treats as an invalid
            // entry.
            //   [1] EL1h — EL1 using SP_EL1.
            //   [2] EL0 AArch64 — from 64-bit user space.
            //   [3] EL0 AArch32 — The kernel only boots 64-bit user programs, with all four slots
            //   routing to invalid entry points.
            //
            // Each group in order: synchronous exception, IRQ, FIQ, and SError.
            // -----------------------------------------------------------------
            r#"
            .align 7
            kernel_ventry {invalid_trap}                         // Synchronous EL1t
            kernel_ventry {invalid_trap}                         // IRQ EL1t
            kernel_ventry {invalid_trap}                         // FIQ EL1t
            kernel_ventry {invalid_trap}                         // SError EL1t

            kernel_ventry {invalid_trap}                         // EL1 Synchronous
            kernel_ventry {handle_interrupt}, enter_el1_irq      // EL1 IRQ
            kernel_ventry {invalid_trap}                         // EL1 FIQ
            kernel_ventry {invalid_trap}                         // EL1 SError

            .if {HARDEN_BHB}
            kernel_ventry {hardened_sync}                       // EL0 64-bit Synchronous
            kernel_ventry {hardened_irq}                        // EL0 64-bit IRQ
            .else
            kernel_ventry {other_svc}, enter_el0_sync            // EL0 64-bit Synchronous
            kernel_ventry {handle_interrupt}, enter_el0_irq      // EL0 64-bit IRQ
            .endif
            kernel_ventry {invalid_trap}                         // EL0 64-bit FIQ
            kernel_ventry {user_error}                           // EL0 64-bit SError

            // EL0 32-bit
            kernel_ventry {invalid_trap}           // EL0 32-bit Synchronous
            kernel_ventry {invalid_trap}           // EL0 32-bit IRQ
            kernel_ventry {invalid_trap}           // EL0 32-bit FIQ
            kernel_ventry {invalid_trap}           // EL0 32-bit SError
            "#,
            LR = const TrapFrame::LR,
            ELR_EL1 = const TrapFrame::PC,
            TPIDR_EL0 = const TrapFrame::TPIDR_EL0,
            TCB_FRAME = const offset_of!(Tcb, frame),
            HARDEN_BHB = const C::CPU_CAP.has_mitigation_bhb as u8,
            ESR_EC_SHIFT = const status::ESR_EC_SHIFT,
            ESR_EC_LEL_SVC64 = const status::ESR_EC_LEL_SVC64,
            SYSCALL_CALL = const Syscall::Call.value(),
            invalid_trap = sym invalid_trap,
            handle_interrupt = sym dispatch::handle_interrupt::<C>,
            user_exception = sym user_exception::<C>,
            handle_call = sym syscall::handle_call::<C>,
            other_svc = sym other_svc::<C>,
            user_error = sym user_error::<C>,
            hardened_sync = sym hardened_el0::<C, false>,
            hardened_irq = sym hardened_el0::<C, true>,
            );
        }

        // This entry uses a separate function section, and the linker can
        // remove unused bypass entries.
        #[moa_sec_macros::naked]
        unsafe extern "C" fn hardened_el0<C: KernelConfig, const IRQ: bool>() -> ! {
            core::arch::naked_asm!(
                kernel_enter!(),
                "mov x20, sp",
                kernel_stack!(),
                harden_bhb!(),
                "6:",
                ".if {IRQ}",
                "sub x0, x20, #{TCB_FRAME}",
                "b {handle_interrupt}",
                ".else",
                dispatch_el0_sync!(""),
                "b {other_svc}",
                ".endif",
                "5:",
                "bl {apply_wa3}",
                ".if !{IRQ}",
                // The system call fast path continues to use the original x0, x1, x6, and x8.
                "ldp x0, x1, [x20]",
                "ldr x6, [x20, #16 * 3]",
                "ldr x8, [x20, #16 * 4]",
                ".endif",
                "b 6b",
                IRQ = const IRQ as u8,
                LR = const TrapFrame::LR,
                ELR_EL1 = const TrapFrame::PC,
                TPIDR_EL0 = const TrapFrame::TPIDR_EL0,
                TCB_FRAME = const offset_of!(Tcb, frame),
                ESR_EC_SHIFT = const status::ESR_EC_SHIFT,
                ESR_EC_LEL_SVC64 = const status::ESR_EC_LEL_SVC64,
                SYSCALL_CALL = const Syscall::Call.value(),
                kernel = sym KERNEL,
                WA3_OFFSET = const offset_of!(KernelState, errata) + ErrataState::WA3_OFFSET,
                apply_wa3 = sym ErrataState::apply_wa3::<C>,
                handle_interrupt = sym dispatch::handle_interrupt::<C>,
                user_exception = sym user_exception::<C>,
                handle_call = sym syscall::handle_call::<C>,
                other_svc = sym other_svc::<C>,
            );
        }

        #[moa_sec_macros::naked]
        #[moa_sec_macros::trap]
        unsafe extern "C" fn invalid_trap() -> ! {
            core::arch::naked_asm!(
                kernel_stack!(),
                "b   {halt}",
                halt = sym arch::__halt,
            );
        }

        #[moa_sec_macros::naked]
        #[moa_sec_macros::trap]
        unsafe extern "C" fn user_exception<C: KernelConfig>() -> ! {
            core::arch::naked_asm!(
                kernel_stack!(),
                "mov x0, x24",
                "mov x1, x25",
                "b   {handle_user_exception}",
                handle_user_exception = sym fault::handle_user_exception::<C>,
            );
        }

        #[moa_sec_macros::naked]
        #[moa_sec_macros::trap]
        unsafe extern "C" fn other_svc<C: KernelConfig>() -> ! {
            core::arch::naked_asm!(
                "cmp  x8, #{SYSCALL_SEND}",
                "b.eq {handle_send}",
                "cmp  x8, #{SYSCALL_REPLY_RECV_CALL}",
                "csel x2, x6, x8, eq",
                "b.eq {handle_reply_recv_call}",
                "b    {handle_other_syscall}",
                SYSCALL_SEND = const Syscall::Send.value(),
                SYSCALL_REPLY_RECV_CALL = const Syscall::ReplyRecvCall.value(),
                handle_send = sym syscall::handle_send::<C>,
                handle_reply_recv_call = sym syscall::handle_reply_recv_call::<C>,
                handle_other_syscall = sym syscall::handle_other_syscall::<C>,
            );
        }

        #[moa_sec_macros::naked]
        #[moa_sec_macros::trap]
        unsafe extern "C" fn user_error<C: KernelConfig>() -> ! {
            core::arch::naked_asm!(
                kernel_enter!(),
                kernel_stack!(),
                ".if {HARDEN_BHB}",
                harden_bhb!(),
                ".endif",
                "b   {handle_user_serror}",
                ".if {HARDEN_BHB}",
                "5: bl {apply_wa3}",
                "b {handle_user_serror}",
                ".endif",
                LR = const TrapFrame::LR,
                ELR_EL1 = const TrapFrame::PC,
                TPIDR_EL0 = const TrapFrame::TPIDR_EL0,
                HARDEN_BHB = const C::CPU_CAP.has_mitigation_bhb as u8,
                kernel = sym KERNEL,
                WA3_OFFSET = const offset_of!(KernelState, errata) + ErrataState::WA3_OFFSET,
                apply_wa3 = sym ErrataState::apply_wa3::<C>,
                handle_user_serror = sym fault::handle_user_serror,
            );
        }
    },
    _ => {
        // These targets only reference constants and handler functions for vector
        // table usage at compile time.
        pub(crate) unsafe extern "C" fn vector<C: KernelConfig>() -> ! {
            let _ = (
                ErrataState::WA3_OFFSET,
                ErrataState::apply_wa3::<C>,
                dispatch::handle_interrupt::<C>,
                fault::handle_user_exception::<C>,
                syscall::handle_call::<C>,
                syscall::handle_send::<C>,
                syscall::handle_reply_recv_call::<C>,
                syscall::handle_other_syscall::<C>,
                fault::handle_user_serror,
            );
            unreachable!()
        }
    },
}
