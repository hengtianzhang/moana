// SPDX-License-Identifier: Apache-2.0
//! 内核异常向量调用的占位处理函数。

use moa_uapi::{AnyObject, Cap, MessageInfo, Reply, Waitable};

use super::{regs, trap};
use crate::kernel::VmFaultType;
use crate::{halt, kernel};

pub(super) extern "C" fn handle_interrupt() -> ! {
    kernel::update_timestamp();
    // 即使当前调度上下文预算不足，本核仍须处理 IRQ。
    let _ = kernel::check_budget();
    kernel::check_interrupt();
    kernel::schedule();
    kernel::activate_thread();
    // SAFETY: IRQ 入口已屏蔽异常，调度与激活已完成。
    unsafe { trap::restore_user_context() }
}

pub(super) extern "C" fn handle_data_fault() -> ! {
    kernel::fastpath_vm_fault(VmFaultType::Data)
}

pub(super) extern "C" fn handle_instruction_fault() -> ! {
    kernel::fastpath_vm_fault(VmFaultType::Instruction)
}

pub(super) extern "C" fn handle_syscall_fastpath_call(
    _cap: Cap<AnyObject>,
    _info: MessageInfo,
) -> ! {
    halt::halt()
}

pub(super) extern "C" fn handle_syscall_fastpath_signal(
    _cap: Cap<AnyObject>,
    _info: MessageInfo,
) -> ! {
    halt::halt()
}

pub(super) extern "C" fn handle_syscall_fastpath_reply_recv_call(
    _src: Cap<Waitable>,
    _info: MessageInfo,
    _reply: Cap<Reply>,
) -> ! {
    halt::halt()
}

pub(super) extern "C" fn handle_syscall_slowpath(
    _cap: Cap<AnyObject>,
    _info: MessageInfo,
    _number: u64,
) -> ! {
    halt::halt()
}

pub(super) extern "C" fn handle_user_exception() -> ! {
    halt::halt()
}

pub(super) extern "C" fn handle_user_serror() -> ! {
    if !regs::serror_can_resume() {
        halt::halt();
    }
    // SAFETY: EL0 异常入口已屏蔽异常并保存当前线程的现场。
    unsafe { trap::restore_user_context() }
}
