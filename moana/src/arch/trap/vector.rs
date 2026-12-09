// SPDX-License-Identifier: Apache-2.0
//! `AArch64` EL1 异常向量。内核入口须将 `VBAR_EL1` 设为 `vector` 的地址。
//! 进入 EL0 前，`SP_EL1` 须指向当前线程独占且 16 字节对齐的 `TrapFrame`。
//! `EL1h` 同步异常和 `SError` 使本核停机，`EL1h` IRQ 仅从 idle 进入。

use super::{dispatch, fault, syscall};
use crate::config::KernelConfig;

cfg_select! {
    all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
        use moa_uapi::Syscall;

        use super::{frame::TrapFrame, status};
        use crate::arch;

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
                // 存储线程 TrapFrame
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

                // 存储线程 spsr, lr 和 sp
                mrs x21, sp_el0
                mrs x22, elr_el1
                mrs x23, spsr_el1
                stp x30, x21, [sp, #{LR}]
                stp x22, x23, [sp, #{ELR_EL1}]

                mrs x21, tpidr_el0
                "
            };
        }

        #[moa_sec_macros::naked]
        #[moa_sec_macros::trap_head]
        pub(crate) unsafe extern "C" fn vector<C: KernelConfig>() -> ! {
            core::arch::naked_asm!(
            // 异常向量表
            //
            // AArch64 向量表按 4 组 × 4 个入口排列，每个入口占 128 字节：
            //   [0] EL1t        — 使用 SP_EL0 的 EL1，本内核将其视为无效入口。
            //   [1] EL1h        — 使用 SP_EL1 的 EL1。
            //   [2] EL0 AArch64 — 来自 64 位用户态。
            //   [3] EL0 AArch32 — 内核仅启动 64 位用户程序，四个槽均走无效入口。
            //
            // 每组依次为同步异常、IRQ、FIQ 和 SError。
            // -----------------------------------------------------------------
            r#"
            .macro kernel_ventry label
            .align 7
            b   \label
            .endm
            kernel_ventry {invalid_trap}           // Synchronous EL1t
            kernel_ventry {invalid_trap}           // IRQ EL1t
            kernel_ventry {invalid_trap}           // FIQ EL1t
            kernel_ventry {invalid_trap}           // SError EL1t

            kernel_ventry {invalid_trap}           // EL1 Synchronous
            kernel_ventry {kernel_irq}             // EL1 IRQ
            kernel_ventry {invalid_trap}           // EL1 FIQ
            kernel_ventry {invalid_trap}           // EL1 SError

            kernel_ventry {user_sync}              // EL0 64-bit Synchronous
            kernel_ventry {user_irq}               // EL0 64-bit IRQ
            kernel_ventry {invalid_trap}           // EL0 64-bit FIQ
            kernel_ventry {user_error}             // EL0 64-bit SError

            // EL0 32-bit
            kernel_ventry {invalid_trap}           // EL0 32-bit Synchronous
            kernel_ventry {invalid_trap}           // EL0 32-bit IRQ
            kernel_ventry {invalid_trap}           // EL0 32-bit FIQ
            kernel_ventry {invalid_trap}           // EL0 32-bit SError
            .align 7
            "#,
            invalid_trap = sym invalid_trap,
            kernel_irq = sym kernel_irq::<C>,
            user_sync = sym user_sync::<C>,
            user_irq = sym user_irq::<C>,
            user_error = sym user_error,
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
        unsafe extern "C" fn kernel_irq<C: KernelConfig>() -> ! {
            core::arch::naked_asm!(
                "mov x0, xzr",
                kernel_stack!(),
                "b   {handle_interrupt}",
                handle_interrupt = sym dispatch::handle_interrupt::<C>,
            );
        }

        #[moa_sec_macros::naked]
        #[moa_sec_macros::trap]
        unsafe extern "C" fn user_sync<C: KernelConfig>() -> ! {
            core::arch::naked_asm!(
                kernel_enter!(),
                "mrs  x25, esr_el1",
                "lsr  w24, w25, #{ESR_EC_SHIFT}",
                "cmp  w24, #{ESR_EC_LEL_SVC64}",
                "b.eq 2f",
                "stp x22, x21, [sp, #{FAULT_IP}]",
                kernel_stack!(),
                "mov  x0, x24",
                "mov  x1, x25",
                "b    {handle_user_exception}",
                "2:", // SVC64
                "sub  x22, x22, #4",
                "stp  x22, x21, [sp, #{FAULT_IP}]",
                kernel_stack!(),
                "cmp  x8, #{SYSCALL_CALL}",
                "b.eq {handle_call}",
                "cmp  x8, #{SYSCALL_SEND}",
                "b.eq {handle_send}",
                "cmp  x8, #{SYSCALL_REPLY_RECV_CALL}",
                "csel x2, x6, x8, eq",
                "b.eq {handle_reply_recv_call}",
                "b    {handle_other_syscall}",
                ESR_EC_SHIFT = const status::ESR_EC_SHIFT,
                ESR_EC_LEL_SVC64 = const status::ESR_EC_LEL_SVC64,
                SYSCALL_CALL = const Syscall::Call.value(),
                SYSCALL_SEND = const Syscall::Send.value(),
                SYSCALL_REPLY_RECV_CALL = const Syscall::ReplyRecvCall.value(),
                FAULT_IP = const TrapFrame::FAULT_IP,
                LR = const TrapFrame::LR,
                ELR_EL1 = const TrapFrame::PC,
                handle_user_exception = sym fault::handle_user_exception::<C>,
                handle_call = sym syscall::handle_call::<C>,
                handle_send = sym syscall::handle_send::<C>,
                handle_reply_recv_call = sym syscall::handle_reply_recv_call::<C>,
                handle_other_syscall = sym syscall::handle_other_syscall::<C>,
            );
        }

        #[moa_sec_macros::naked]
        #[moa_sec_macros::trap]
        unsafe extern "C" fn user_irq<C: KernelConfig>() -> ! {
            core::arch::naked_asm!(
                kernel_enter!(),
                "stp x22, x21, [sp, #{FAULT_IP}]",
                "mov x0, sp",
                kernel_stack!(),
                "b   {handle_interrupt}",
                FAULT_IP = const TrapFrame::FAULT_IP,
                LR = const TrapFrame::LR,
                ELR_EL1 = const TrapFrame::PC,
                handle_interrupt = sym dispatch::handle_interrupt::<C>,
            );
        }

        #[moa_sec_macros::naked]
        #[moa_sec_macros::trap]
        unsafe extern "C" fn user_error() -> ! {
            core::arch::naked_asm!(
                kernel_enter!(),
                "stp x22, x21, [sp, #{FAULT_IP}]",
                kernel_stack!(),
                "b   {handle_user_serror}",
                FAULT_IP = const TrapFrame::FAULT_IP,
                LR = const TrapFrame::LR,
                ELR_EL1 = const TrapFrame::PC,
                handle_user_serror = sym fault::handle_user_serror,
            );
        }

    }
    _ => {
        // 这些目标仅在编译期引用向量表的 Rust 处理函数。
        pub(crate) unsafe extern "C" fn vector<C: KernelConfig>() -> ! {
            let _ = (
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
    }
}
