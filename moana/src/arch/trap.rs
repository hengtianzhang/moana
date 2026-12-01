// SPDX-License-Identifier: Apache-2.0
//! `AArch64` EL1 异常向量。内核入口须将 `VBAR_EL1` 设为 `vector` 的地址。
//! 进入 EL0 前，`SP_EL1` 须指向当前线程独占且 16 字节对齐的 `TrapFrame`。
//! `EL1h` 同步异常和 `SError` 使本核停机，`EL1h` IRQ 仅从 idle 进入。

use super::{debug, handlers};
use crate::kernel::Tcb;

cfg_select! {
    all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
        use core::mem::offset_of;

        use moa_uapi::Syscall;

        use super::frame::TrapFrame;
        use super::regs;
        use crate::halt;

        core::arch::global_asm!(
            // -----------------------------------------------------------------
            // Asm Macros
            // -----------------------------------------------------------------
            r"
            .macro kernel_ventry label
            .align 7
            b   \label
            .endm

            .macro kernel_stack
                adrp x19, __stack_top
                add  sp, x19, :lo12:__stack_top
            .endm

            .macro kernel_enter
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
                mrs x22, tpidrro_el0
                stp x21, x22, [sp, #{TPIDR_EL0}]
            .endm
            ",

            // -----------------------------------------------------------------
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
            .pushsection ".trap.head", "ax"
            .align 11
        .global vector; .type vector, @function
        vector:
            kernel_ventry .Linvalid_trap            // Synchronous EL1t
            kernel_ventry .Linvalid_trap            // IRQ EL1t
            kernel_ventry .Linvalid_trap            // FIQ EL1t
            kernel_ventry .Linvalid_trap            // SError EL1t

            kernel_ventry .Linvalid_trap            // EL1 Synchronous
            kernel_ventry .Lkernel_irq              // EL1 IRQ
            kernel_ventry .Linvalid_trap            // EL1 FIQ
            kernel_ventry .Linvalid_trap            // EL1 SError

            kernel_ventry .Luser_sync               // EL0 64-bit Synchronous
            kernel_ventry .Luser_irq                // EL0 64-bit IRQ
            kernel_ventry .Linvalid_trap            // EL0 64-bit FIQ
            kernel_ventry .Luser_error              // EL0 64-bit SError

            // EL0 32-bit
            kernel_ventry .Linvalid_trap            // EL0 32-bit Synchronous
            kernel_ventry .Linvalid_trap            // EL0 32-bit IRQ
            kernel_ventry .Linvalid_trap            // EL0 32-bit FIQ
            kernel_ventry .Linvalid_trap            // EL0 32-bit SError
            .align 7
        .size vector, . - vector
            .popsection
            "#,

            // -----------------------------------------------------------------
            // Handlers
            // -----------------------------------------------------------------
            r#"
            .pushsection ".trap.text", "ax"
        .Linvalid_trap:
            kernel_stack
            b   {halt}

        .Lkernel_irq:
            kernel_stack
            b   {handle_interrupt}

        .Luser_sync:
            kernel_enter

            mrs  x25, esr_el1
            lsr  w24, w25, #{ESR_EC_SHIFT}
            cmp  x24, #{ESR_EC_LEL_DABT}
            b.eq .Luser_data_abort
            cmp  x24, #{ESR_EC_LEL_IABT}
            b.eq .Luser_instruction_abort
            cmp  x24, #{ESR_EC_LEL_SVC64}
            b.eq .Luser_syscall
            b    .Luser_exception

        .Luser_data_abort:
            mrs x20, elr_el1
            str x20, [sp, #{FAULT_IP}]
            kernel_stack
            b   {handle_data_fault}

        .Luser_instruction_abort:
            mrs x20, elr_el1
            str x20, [sp, #{FAULT_IP}]
            kernel_stack
            b   {handle_instruction_fault}

        .Luser_syscall:
            mrs  x20, elr_el1
            sub  x20, x20, #4
            str  x20, [sp, #{FAULT_IP}]
            kernel_stack

            cmp  x8, #{SYSCALL_CALL}
            b.eq {handle_syscall_fastpath_call}
            cmp  x8, #{SYSCALL_SEND}
            b.eq {handle_syscall_fastpath_signal}
            cmp  x8, #{SYSCALL_REPLY_RECV_CALL}
            mov  x2, x6
            b.eq {handle_syscall_fastpath_reply_recv_call}

            mov  x2, x8
            b    {handle_syscall_slowpath}

        .Luser_exception:
            mrs x20, elr_el1
            str x20, [sp, #{FAULT_IP}]
            kernel_stack
            b   {handle_user_exception}

        .Luser_irq:
            kernel_enter
            mrs x20, elr_el1
            str x20, [sp, #{FAULT_IP}]
            kernel_stack
            b   {handle_interrupt}

        .Luser_error:
            kernel_enter
            mrs x20, elr_el1
            str x20, [sp, #{FAULT_IP}]
            kernel_stack
            b   {handle_user_serror}

            .popsection
            "#,

            halt = sym halt::halt,
            ESR_EC_SHIFT = const regs::ESR_EC_SHIFT,
            ESR_EC_LEL_DABT = const regs::ESR_EC_LEL_DABT,
            ESR_EC_LEL_IABT = const regs::ESR_EC_LEL_IABT,
            ESR_EC_LEL_SVC64 = const regs::ESR_EC_LEL_SVC64,
            SYSCALL_CALL = const Syscall::Call.value(),
            SYSCALL_SEND = const Syscall::Send.value(),
            SYSCALL_REPLY_RECV_CALL = const Syscall::ReplyRecvCall.value(),
            LR = const offset_of!(TrapFrame, x) + 30 * size_of::<u64>(),
            ELR_EL1 = const offset_of!(TrapFrame, elr_el1),
            FAULT_IP = const offset_of!(TrapFrame, fault_ip),
            TPIDR_EL0 = const offset_of!(TrapFrame, tpidr_el0),
            handle_interrupt = sym handlers::handle_interrupt,
            handle_data_fault = sym handlers::handle_data_fault,
            handle_instruction_fault = sym handlers::handle_instruction_fault,
            handle_user_exception = sym handlers::handle_user_exception,
            handle_syscall_fastpath_call = sym handlers::handle_syscall_fastpath_call,
            handle_syscall_fastpath_signal = sym handlers::handle_syscall_fastpath_signal,
            handle_syscall_fastpath_reply_recv_call = sym handlers::handle_syscall_fastpath_reply_recv_call,
            handle_syscall_slowpath = sym handlers::handle_syscall_slowpath,
            handle_user_serror = sym handlers::handle_user_serror,
        );
    }
    _ => {
        // 这些目标仅在编译期引用向量表的 Rust 处理函数。
        const _: () = {
            let _ = (
                handlers::handle_interrupt,
                handlers::handle_data_fault,
                handlers::handle_instruction_fault,
                handlers::handle_user_exception,
                handlers::handle_syscall_fastpath_call,
                handlers::handle_syscall_fastpath_signal,
                handlers::handle_syscall_fastpath_reply_recv_call,
                handlers::handle_syscall_slowpath,
                handlers::handle_user_serror,
            );
        };
    }
}

/// 恢复当前线程并返回 EL0，保留其现场地址作为下次异常入口的 `SP_EL1`。
///
/// # Safety
/// 须在屏蔽异常的 `EL1h` 调用。已选线程的 EL0 现场和地址空间须已就绪。
#[moa_sec_macros::trap]
pub(super) unsafe fn restore_user_context() -> ! {
    let tcb = Tcb::current();

    debug::restore_user_dbg_context(tcb);

    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: 当前 TCB 由本核独占，返回 EL0 及下次异常入栈期间地址稳定。
            let frame = unsafe { &raw mut (*tcb).frame };
            // SAFETY: 现场与 kernel_enter 使用相同布局，所有临时寄存器均在 eret 前恢复。
            unsafe {
                core::arch::asm!(
                    "mov sp, {frame}",
                    "ldp x30, x21, [sp, #{LR}]",
                    "ldp x22, x23, [sp, #{ELR_EL1}]",
                    "msr sp_el0, x21",
                    "msr elr_el1, x22",
                    "msr spsr_el1, x23",
                    "ldp x21, x22, [sp, #{TPIDR_EL0}]",
                    "msr tpidr_el0, x21",
                    "msr tpidrro_el0, x22",

                    "ldp x0,  x1,  [sp, #16 * 0]",
                    "ldp x2,  x3,  [sp, #16 * 1]",
                    "ldp x4,  x5,  [sp, #16 * 2]",
                    "ldp x6,  x7,  [sp, #16 * 3]",
                    "ldp x8,  x9,  [sp, #16 * 4]",
                    "ldp x10, x11, [sp, #16 * 5]",
                    "ldp x12, x13, [sp, #16 * 6]",
                    "ldp x14, x15, [sp, #16 * 7]",
                    "ldp x16, x17, [sp, #16 * 8]",
                    "ldp x18, x19, [sp, #16 * 9]",
                    "ldp x20, x21, [sp, #16 * 10]",
                    "ldp x22, x23, [sp, #16 * 11]",
                    "ldp x24, x25, [sp, #16 * 12]",
                    "ldp x26, x27, [sp, #16 * 13]",
                    "ldp x28, x29, [sp, #16 * 14]",
                    "eret",
                    frame = in(reg) frame,
                    LR = const offset_of!(TrapFrame, x) + 30 * size_of::<u64>(),
                    ELR_EL1 = const offset_of!(TrapFrame, elr_el1),
                    TPIDR_EL0 = const offset_of!(TrapFrame, tpidr_el0),
                    options(noreturn),
                );
            }
        }
        _ => {
            unreachable!()
        }
    }
}

/// 在 `AArch64` 内核态设置本核的 DAIF 屏蔽位，屏蔽调试异常、SError、IRQ 和 FIQ。
#[inline(always)]
pub(crate) fn disable_exceptions() {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: 内核在 EL1 执行，可以设置本核的异常屏蔽位。
            unsafe { core::arch::asm!("msr daifset, #0xf", options(nostack, preserves_flags)) };
        }
        _ => unreachable!(),
    }
}
