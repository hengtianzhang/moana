//! 按 [`Syscall`] 原型实现参数、结果与架构寄存器之间的转换。
//!
//! 此层不读取 TLS，不持有 IPC buffer，也不转换内核对象错误。
//! MR0–MR3 分别传入和返回；能力、badge 和消息头保留 UAPI 类型。

use moa_uapi::{AnyObject, Badge, Cap, MessageInfo, Reply, Syscall, Waitable};

use super::arch;

/// 发送消息，无返回值。
#[inline(always)]
pub(crate) unsafe fn send(
    dest: Cap<AnyObject>,
    info: MessageInfo,
    mr0: u64,
    mr1: u64,
    mr2: u64,
    mr3: u64,
) {
    // SAFETY: 调用者保证能力操作与内核访问内存的安全条件。
    unsafe {
        arch::syscall6(Syscall::Send.value(), dest.value(), info.value(), mr0, mr1, mr2, mr3);
    }
}

/// 尝试发送消息，无返回值。
#[inline(always)]
pub(crate) unsafe fn try_send(
    dest: Cap<AnyObject>,
    info: MessageInfo,
    mr0: u64,
    mr1: u64,
    mr2: u64,
    mr3: u64,
) {
    // SAFETY: 调用者保证能力操作与内核访问内存的安全条件。
    unsafe {
        arch::syscall6(Syscall::TrySend.value(), dest.value(), info.value(), mr0, mr1, mr2, mr3);
    }
}

/// 接收消息，不使用显式回复对象。
#[inline(always)]
pub(crate) unsafe fn recv(src: Cap<Waitable>) -> (Badge, MessageInfo, u64, u64, u64, u64) {
    // SAFETY: 调用者保证能力操作与内核访问内存的安全条件。
    received(unsafe { arch::syscall1_6out(Syscall::Recv.value(), src.value()) })
}

/// 尝试接收消息，不使用显式回复对象。
#[inline(always)]
pub(crate) unsafe fn try_recv(src: Cap<Waitable>) -> (Badge, MessageInfo, u64, u64, u64, u64) {
    // SAFETY: 调用者保证能力操作与内核访问内存的安全条件。
    received(unsafe { arch::syscall1_6out(Syscall::TryRecv.value(), src.value()) })
}

/// 发出请求并接收回复。
#[inline(always)]
pub(crate) unsafe fn call(
    dest: Cap<AnyObject>,
    info: MessageInfo,
    mr0: u64,
    mr1: u64,
    mr2: u64,
    mr3: u64,
) -> (Badge, MessageInfo, u64, u64, u64, u64) {
    // SAFETY: 调用者保证能力操作与内核访问内存的安全条件。
    received(unsafe {
        arch::syscall6_6out(Syscall::Call.value(), dest.value(), info.value(), mr0, mr1, mr2, mr3)
    })
}

/// 接收调用，x6 指定回复对象。
#[inline(always)]
pub(crate) unsafe fn recv_call(
    src: Cap<Waitable>,
    reply: Cap<Reply>,
) -> (Badge, MessageInfo, u64, u64, u64, u64) {
    // SAFETY: 调用者保证能力操作与内核访问内存的安全条件。
    received(unsafe {
        arch::syscall1_x6_6out(Syscall::RecvCall.value(), src.value(), reply.value())
    })
}

/// 尝试接收调用，x6 指定回复对象。
#[inline(always)]
pub(crate) unsafe fn try_recv_call(
    src: Cap<Waitable>,
    reply: Cap<Reply>,
) -> (Badge, MessageInfo, u64, u64, u64, u64) {
    // SAFETY: 调用者保证能力操作与内核访问内存的安全条件。
    received(unsafe {
        arch::syscall1_x6_6out(Syscall::TryRecvCall.value(), src.value(), reply.value())
    })
}

/// 回复并接收调用，x6 指定回复对象。
#[inline(always)]
pub(crate) unsafe fn reply_recv_call(
    src: Cap<Waitable>,
    info: MessageInfo,
    mr0: u64,
    mr1: u64,
    mr2: u64,
    mr3: u64,
    reply: Cap<Reply>,
) -> (Badge, MessageInfo, u64, u64, u64, u64) {
    // SAFETY: 调用者保证能力操作与内核访问内存的安全条件。
    received(unsafe {
        arch::syscall7_6out(
            Syscall::ReplyRecvCall.value(),
            src.value(),
            info.value(),
            mr0,
            mr1,
            mr2,
            mr3,
            reply.value(),
        )
    })
}

/// 尝试发送后接收调用，x6 指定回复对象，x7 指定发送目标。
#[expect(clippy::too_many_arguments, reason = "参数顺序与 UAPI 原型一致，MR0–MR3 分别传入")]
#[inline(always)]
pub(crate) unsafe fn try_send_recv_call(
    src: Cap<Waitable>,
    info: MessageInfo,
    mr0: u64,
    mr1: u64,
    mr2: u64,
    mr3: u64,
    reply: Cap<Reply>,
    dest: Cap<AnyObject>,
) -> (Badge, MessageInfo, u64, u64, u64, u64) {
    // SAFETY: 调用者保证能力操作与内核访问内存的安全条件。
    received(unsafe {
        arch::syscall8_6out(
            Syscall::TrySendRecvCall.value(),
            src.value(),
            info.value(),
            mr0,
            mr1,
            mr2,
            mr3,
            reply.value(),
            dest.value(),
        )
    })
}

/// 尝试发送后接收消息，x7 指定发送目标。
#[inline(always)]
pub(crate) unsafe fn try_send_recv(
    src: Cap<Waitable>,
    info: MessageInfo,
    mr0: u64,
    mr1: u64,
    mr2: u64,
    mr3: u64,
    dest: Cap<AnyObject>,
) -> (Badge, MessageInfo, u64, u64, u64, u64) {
    // SAFETY: 调用者保证能力操作与内核访问内存的安全条件。
    received(unsafe {
        arch::syscall6_x7_6out(
            Syscall::TrySendRecv.value(),
            src.value(),
            info.value(),
            mr0,
            mr1,
            mr2,
            mr3,
            dest.value(),
        )
    })
}

/// 放弃当前补充片的剩余预算。
#[inline(always)]
pub(crate) fn yield_budget() {
    // SAFETY: 此调用只调整调度状态，ABI 不接受参数且不改写返回寄存器。
    unsafe { arch::syscall0(Syscall::YieldBudget.value()) };
}

#[inline(always)]
const fn received(
    (badge, info, mr0, mr1, mr2, mr3): (u64, u64, u64, u64, u64, u64),
) -> (Badge, MessageInfo, u64, u64, u64, u64) {
    (Badge::from(badge), MessageInfo::from(info), mr0, mr1, mr2, mr3)
}
