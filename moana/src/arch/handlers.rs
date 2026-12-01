// SPDX-License-Identifier: Apache-2.0
//! 内核异常向量调用的占位处理函数。

use moa_uapi::{AnyObject, Cap, MessageInfo, Reply, Waitable};

use crate::halt;

pub(super) extern "C" fn handle_interrupt() -> ! {
    halt::halt()
}

pub(super) extern "C" fn handle_user_serror() -> ! {
    halt::halt()
}

pub(super) extern "C" fn handle_data_fault() -> ! {
    halt::halt()
}

pub(super) extern "C" fn handle_instruction_fault() -> ! {
    halt::halt()
}

pub(super) extern "C" fn handle_user_exception() -> ! {
    halt::halt()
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
