// SPDX-License-Identifier: Apache-2.0
//! `AArch64` EL1 异常向量。内核入口须将 `VBAR_EL1` 设为 `vector` 的地址。
//! 进入 EL0 前，`SP_EL1` 须指向当前线程独占且 16 字节对齐的 `TrapFrame`。
//! `EL1h` 同步异常和 `SError` 使本核停机，`EL1h` IRQ 仅从 idle 进入。

use moa_uapi::MessageInfo;

use super::{debug, handlers};
use crate::config::KernelConfig;
use crate::kernel::Tcb;
use crate::syscall::KernelEntry;

cfg_select! {
    all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
        use core::mem::offset_of;

        use moa_uapi::Syscall;

        use super::frame::TrapFrame;
        use super::regs;
        use crate::halt;
        use crate::kernel::KERNEL;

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
            fn eret_ipc(
                badge: u64,
                info: MessageInfo,
                registers: *const TrapFrame,
                ttbr: u64,
                frame: *mut TrapFrame,
            ) -> !;
            fn eret_thread(frame: *mut TrapFrame, ttbr: u64) -> !;
        }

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

        #[unsafe(naked)]
        #[unsafe(link_section = ".trap.head")]
        pub(super) unsafe extern "C" fn vector<C: KernelConfig>() -> ! {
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

        #[unsafe(naked)]
        #[unsafe(link_section = ".trap.text")]
        unsafe extern "C" fn invalid_trap() -> ! {
            core::arch::naked_asm!(
                kernel_stack!(),
                "b   {halt}",
                halt = sym halt::halt,
            );
        }

        #[unsafe(naked)]
        #[unsafe(link_section = ".trap.text")]
        unsafe extern "C" fn kernel_irq<C: KernelConfig>() -> ! {
            core::arch::naked_asm!(
                "mov x0, xzr",
                kernel_stack!(),
                "b   {handle_interrupt}",
                handle_interrupt = sym handlers::handle_interrupt::<C>,
            );
        }

        #[unsafe(naked)]
        #[unsafe(link_section = ".trap.text")]
        unsafe extern "C" fn user_sync<C: KernelConfig>() -> ! {
            core::arch::naked_asm!(
                kernel_enter!(),
                "mrs  x25, esr_el1",
                "lsr  w24, w25, #{ESR_EC_SHIFT}",
                "cmp  w24, #{ESR_EC_LEL_SVC64}",
                "b.eq 2f",
                "stp x22, x21, [sp, #{FAULT_IP}]",
                kernel_stack!(),
                "cmp  w24, #{ESR_EC_LEL_DABT}",
                "b.eq {handle_data_fault}",
                "cmp  w24, #{ESR_EC_LEL_IABT}",
                "b.eq {handle_instruction_fault}",
                "b    {handle_user_exception}",
                "2:", // SVC64
                "sub  x22, x22, #4",
                "stp  x22, x21, [sp, #{FAULT_IP}]",
                kernel_stack!(),
                "cmp  x8, #{SYSCALL_CALL}",
                "b.eq {handle_syscall_fastpath_call}",
                "cmp  x8, #{SYSCALL_SEND}",
                "b.eq {handle_syscall_fastpath_signal}",
                "cmp  x8, #{SYSCALL_REPLY_RECV_CALL}",
                "mov  x2, x6",
                "b.eq {handle_syscall_fastpath_reply_recv_call}",
                "mov  x2, x8",
                "b    {handle_syscall_slowpath}",
                ESR_EC_SHIFT = const regs::ESR_EC_SHIFT,
                ESR_EC_LEL_DABT = const regs::ESR_EC_LEL_DABT,
                ESR_EC_LEL_IABT = const regs::ESR_EC_LEL_IABT,
                ESR_EC_LEL_SVC64 = const regs::ESR_EC_LEL_SVC64,
                SYSCALL_CALL = const Syscall::Call.value(),
                SYSCALL_SEND = const Syscall::Send.value(),
                SYSCALL_REPLY_RECV_CALL = const Syscall::ReplyRecvCall.value(),
                FAULT_IP = const offset_of!(TrapFrame, fault_ip),
                LR = const offset_of!(TrapFrame, x) + 30 * size_of::<u64>(),
                ELR_EL1 = const offset_of!(TrapFrame, elr_el1),
                handle_data_fault = sym handlers::handle_data_fault::<C>,
                handle_instruction_fault = sym handlers::handle_instruction_fault::<C>,
                handle_user_exception = sym handlers::handle_user_exception::<C>,
                handle_syscall_fastpath_call = sym handlers::handle_syscall_fastpath_call::<C>,
                handle_syscall_fastpath_signal = sym handlers::handle_syscall_fastpath_signal::<C>,
                handle_syscall_fastpath_reply_recv_call = sym handlers::handle_syscall_fastpath_reply_recv_call::<C>,
                handle_syscall_slowpath = sym handlers::handle_syscall_slowpath::<C>,
            );
        }

        #[unsafe(naked)]
        #[unsafe(link_section = ".trap.text")]
        unsafe extern "C" fn user_irq<C: KernelConfig>() -> ! {
            core::arch::naked_asm!(
                kernel_enter!(),
                "stp x22, x21, [sp, #{FAULT_IP}]",
                "mov x0, sp",
                kernel_stack!(),
                "b   {handle_interrupt}",
                FAULT_IP = const offset_of!(TrapFrame, fault_ip),
                LR = const offset_of!(TrapFrame, x) + 30 * size_of::<u64>(),
                ELR_EL1 = const offset_of!(TrapFrame, elr_el1),
                handle_interrupt = sym handlers::handle_interrupt::<C>,
            );
        }

        #[unsafe(naked)]
        #[unsafe(link_section = ".trap.text")]
        unsafe extern "C" fn user_error() -> ! {
            core::arch::naked_asm!(
                kernel_enter!(),
                "stp x22, x21, [sp, #{FAULT_IP}]",
                kernel_stack!(),
                "b   {handle_user_serror}",
                FAULT_IP = const offset_of!(TrapFrame, fault_ip),
                LR = const offset_of!(TrapFrame, x) + 30 * size_of::<u64>(),
                ELR_EL1 = const offset_of!(TrapFrame, elr_el1),
                handle_user_serror = sym handlers::handle_user_serror,
            );
        }

        core::arch::global_asm!(r#"
        .pushsection ".trap.text", "ax"
        .global eret_thread; .type eret_thread, @function
        eret_thread:
            mov x3, x1
            mov x2, x0
            mov x4, x0
            ldp x0, x1, [x2]

        .global eret_ipc; .type eret_ipc, @function
        eret_ipc:
            // x2 指向返回消息字，x3 为 TTBR0，x4 为接收方现场。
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
            tbnz x3, #0, 2f
            msr ttbr0_el1, x3
        2:
            ldp x2, x3, [x2, #16 * 1]
            eret
        .size eret_ipc, . - eret_ipc
        .size eret_thread, . - eret_thread

            .popsection
            "#,

            LR = const offset_of!(TrapFrame, x) + 30 * size_of::<u64>(),
            ELR_EL1 = const offset_of!(TrapFrame, elr_el1),
            TPIDR_EL0 = const offset_of!(TrapFrame, tpidr_el0),
        );
    }
    _ => {
        // 这些目标仅在编译期引用向量表的 Rust 处理函数。
        pub(super) unsafe extern "C" fn vector<C: KernelConfig>() -> ! {
            let _ = (
                handlers::handle_interrupt::<C>,
                handlers::handle_data_fault::<C>,
                handlers::handle_instruction_fault::<C>,
                handlers::handle_user_exception::<C>,
                handlers::handle_syscall_fastpath_call::<C>,
                handlers::handle_syscall_fastpath_signal::<C>,
                handlers::handle_syscall_fastpath_reply_recv_call::<C>,
                handlers::handle_syscall_slowpath::<C>,
                handlers::handle_user_serror,
            );
            unreachable!()
        }
    }
}

// 本核 TTBR0 的 CnP 位始终为零，以最低位表示返回时沿用原地址空间。
pub(super) const KEEP_TTBR0: u64 = 1;

/// 恢复当前线程并返回 EL0，保留其现场地址作为下次异常入口的 `SP_EL1`。
///
/// # Safety
/// 须在屏蔽异常的 `EL1h` 调用。已选线程的 EL0 现场和地址空间须已就绪。
#[moa_sec_macros::trap]
pub(crate) unsafe fn restore_user_context() -> ! {
    // SAFETY: 调用者已选中有完整现场的用户线程。
    unsafe { restore_thread(KEEP_TTBR0) }
}

#[inline(always)]
unsafe fn prepare_thread() {
    // SAFETY: 被选中线程独占寄存器现场，返回前恢复本核扩展状态。
    unsafe {
        #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
        KERNEL.fake_lock().context.fp.prepare();
        debug::restore();
    }
}

/// 恢复调度器选中的线程，调用者已将其地址写入 `TPIDR_EL1`。
#[moa_sec_macros::trap]
pub(super) unsafe fn restore_thread(ttbr: u64) -> ! {
    // SAFETY: 调用者已选中线程，本核屏蔽异常直至 ERET。
    unsafe { prepare_thread() };
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: 被选中线程的返回现场已就绪。
            unsafe {
                eret_thread(&raw mut (*Tcb::current()).frame, ttbr)
            }
        }
        _ => { let _ = ttbr; unreachable!() }
    }
}

/// 快速交接时直接用 x0、x1 返回 badge 和消息头。
#[inline(always)]
pub(super) unsafe fn restore_ipc(
    badge: u64,
    info: MessageInfo,
    ttbr: u64,
    registers: *const Tcb,
) -> ! {
    // SAFETY: 调用者已选中线程，本核屏蔽异常直至 ERET。
    unsafe { prepare_thread() };
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: 本核已提交 IPC 并选中接收线程，直至 ERET 都屏蔽异常。
            unsafe {
                eret_ipc(badge, info, &raw const (*registers).frame, ttbr, &raw mut (*Tcb::current()).frame)
            }
        }
        _ => { let _ = (badge, info, ttbr, registers); unreachable!() }
    }
}

impl<C: KernelConfig> KernelEntry<'_, C> {
    /// 返回被打断的同一 EL0 线程，其栈、TLS、异常返回寄存器、调试及 FP 状态仍在硬件中。
    #[inline(always)]
    pub(super) unsafe fn resume_current(self) -> ! {
        let thread = self.current();
        self.unlock();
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
                        "eret",
                        frame = in(reg) &raw mut (*thread).frame,
                        LR = const offset_of!(TrapFrame, x) + 30 * size_of::<u64>(),
                        options(noreturn),
                    )
                }
            }
            _ => { let _ = thread; unreachable!() }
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
