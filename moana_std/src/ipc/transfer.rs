//! Endpoint 消息传输，按 UAPI 寄存器约定传参，不读取 TLS 或搬运缓冲区内容。

use moa_uapi::Cap;
pub use moa_uapi::{Badge, Endpoint, MessageInfo, Reply, Waitable};

use crate::sys;

/// 向 endpoint 发送消息；返回不表示消息已交付。
///
/// MR0–MR3 直接通过参数传入，不读取缓冲区前四槽。
/// 仅发送至多四个 MR 且不附带能力时，无需 IPC buffer。
/// MR4+ 和附带能力须由调用者提前写入当前线程绑定的缓冲区。
///
/// # Safety
///
/// 内核访问的缓冲区须有效、已初始化且独占；调用前须结束对它的 Rust 借用。
/// 能力操作不得破坏存活的 Rust 内存、引用及线程上下文不变量。
#[inline(always)]
pub unsafe fn send(dest: Cap<Endpoint>, info: MessageInfo, mr0: u64, mr1: u64, mr2: u64, mr3: u64) {
    // SAFETY: 调用者保证能力操作与内核访问内存的安全条件。
    unsafe { sys::send(dest.erase(), info, mr0, mr1, mr2, mr3) };
}

/// 非阻塞发送消息，不报告是否交付；消息传递方式同 [`send`]。
///
/// # Safety
///
/// 同 [`send`]。
#[inline(always)]
pub unsafe fn try_send(
    dest: Cap<Endpoint>,
    info: MessageInfo,
    mr0: u64,
    mr1: u64,
    mr2: u64,
    mr3: u64,
) {
    // SAFETY: 调用者保证发送安全条件。
    unsafe { sys::try_send(dest.erase(), info, mr0, mr1, mr2, mr3) };
}

/// 向 endpoint 发出请求并接收回复，返回 `(badge, info, mr0, mr1, mr2, mr3)`。
///
/// MR0–MR3 直接传入并返回，不与缓冲区前四槽同步；其余消息字及能力通过缓冲区传输。
/// 返回值的含义和有效范围见 [`moa_uapi::Syscall::Call`]。
///
/// # Safety
///
/// 同 [`send`]；安全条件同时适用于请求和回复，接收路径须指向允许写入的能力槽。
#[inline(always)]
pub unsafe fn call(
    dest: Cap<Endpoint>,
    info: MessageInfo,
    mr0: u64,
    mr1: u64,
    mr2: u64,
    mr3: u64,
) -> (Badge, MessageInfo, u64, u64, u64, u64) {
    // SAFETY: 调用者保证调用及请求、回复所涉及内存的安全条件。
    unsafe { sys::call(dest.erase(), info, mr0, mr1, mr2, mr3) }
}

/// 接收消息，不提供回复对象，返回 `(badge, info, mr0, mr1, mr2, mr3)`。
///
/// MR0–MR3 直接返回，不写入缓冲区前四槽；其余消息字及能力由内核写入绑定的缓冲区。
/// 收到通知时只有 badge 有效；消息的有效 MR 数量由返回的 info 指定。
/// 具体行为见 [`moa_uapi::Syscall::Recv`]。
///
/// # Safety
///
/// 同 [`send`]；内核可能写入接收缓冲区，接收路径须指向允许写入的能力槽。
#[inline(always)]
pub unsafe fn recv(src: Cap<Waitable>) -> (Badge, MessageInfo, u64, u64, u64, u64) {
    // SAFETY: 调用者保证接收和内核访问内存的安全条件。
    unsafe { sys::recv(src) }
}

/// 非阻塞接收消息，结果形式同 [`recv`]。
///
/// 没有消息或信号时只有零 badge 有效；零 badge 的含义仍须由应用约定区分。
/// 具体行为见 [`moa_uapi::Syscall::TryRecv`]。
///
/// # Safety
///
/// 同 [`recv`]。
#[inline(always)]
pub unsafe fn try_recv(src: Cap<Waitable>) -> (Badge, MessageInfo, u64, u64, u64, u64) {
    // SAFETY: 调用者保证接收和内核访问内存的安全条件。
    unsafe { sys::try_recv(src) }
}

/// 接收请求并提供回复对象，结果形式同 [`recv`]。
/// 具体行为见 [`moa_uapi::Syscall::RecvCall`]。
///
/// # Safety
///
/// 同 [`recv`]；调用者须维护回复关系及其调度上下文不变量。
#[inline(always)]
pub unsafe fn recv_call(
    src: Cap<Waitable>,
    reply: Cap<Reply>,
) -> (Badge, MessageInfo, u64, u64, u64, u64) {
    // SAFETY: 调用者保证接收、回复对象和内核访问内存的安全条件。
    unsafe { sys::recv_call(src, reply) }
}

/// 非阻塞接收请求并提供回复对象，结果形式及有效范围同 [`try_recv`]。
/// 具体行为见 [`moa_uapi::Syscall::TryRecvCall`]。
///
/// # Safety
///
/// 同 [`recv_call`]。
#[inline(always)]
pub unsafe fn try_recv_call(
    src: Cap<Waitable>,
    reply: Cap<Reply>,
) -> (Badge, MessageInfo, u64, u64, u64, u64) {
    // SAFETY: 调用者保证接收、回复对象和内核访问内存的安全条件。
    unsafe { sys::try_recv_call(src, reply) }
}

/// 在一次陷入中回复并接收下一请求，结果形式同 [`recv`]。
/// 具体行为见 [`moa_uapi::Syscall::ReplyRecvCall`]。
///
/// # Safety
///
/// 同时满足 [`send`] 和 [`recv_call`] 的安全条件。
#[inline(always)]
pub unsafe fn reply_recv_call(
    src: Cap<Waitable>,
    info: MessageInfo,
    mr0: u64,
    mr1: u64,
    mr2: u64,
    mr3: u64,
    reply: Cap<Reply>,
) -> (Badge, MessageInfo, u64, u64, u64, u64) {
    // SAFETY: 调用者保证发送、接收及回复对象的安全条件。
    unsafe { sys::reply_recv_call(src, info, mr0, mr1, mr2, mr3, reply) }
}

/// 非阻塞发送后接收请求，并提供回复对象；结果形式同 [`recv`]。
/// 发送是否成功不通过返回值报告，具体行为见 [`moa_uapi::Syscall::TrySendRecvCall`]。
///
/// # Safety
///
/// 同时满足 [`send`] 和 [`recv_call`] 的安全条件。
#[expect(clippy::too_many_arguments, reason = "参数顺序与 UAPI 原型一致，MR0–MR3 分别传入")]
#[inline(always)]
pub unsafe fn try_send_recv_call(
    src: Cap<Waitable>,
    info: MessageInfo,
    mr0: u64,
    mr1: u64,
    mr2: u64,
    mr3: u64,
    reply: Cap<Reply>,
    dest: Cap<Endpoint>,
) -> (Badge, MessageInfo, u64, u64, u64, u64) {
    // SAFETY: 调用者保证发送、接收及回复对象的安全条件。
    unsafe { sys::try_send_recv_call(src, info, mr0, mr1, mr2, mr3, reply, dest.erase()) }
}

/// 非阻塞发送后接收消息，不提供回复对象；结果形式同 [`recv`]。
/// 发送是否成功不通过返回值报告，具体行为见 [`moa_uapi::Syscall::TrySendRecv`]。
///
/// # Safety
///
/// 同时满足 [`send`] 和 [`recv`] 的安全条件。
#[inline(always)]
pub unsafe fn try_send_recv(
    src: Cap<Waitable>,
    info: MessageInfo,
    mr0: u64,
    mr1: u64,
    mr2: u64,
    mr3: u64,
    dest: Cap<Endpoint>,
) -> (Badge, MessageInfo, u64, u64, u64, u64) {
    // SAFETY: 调用者保证发送及接收的安全条件。
    unsafe { sys::try_send_recv(src, info, mr0, mr1, mr2, mr3, dest.erase()) }
}

/// 回复 reply 中保存的调用者，消息传递方式同 [`send`]。
///
/// # Safety
///
/// 同 [`send`]；调用者须维护回复关系及其调度上下文不变量。
#[inline(always)]
pub unsafe fn reply(dest: Cap<Reply>, info: MessageInfo, mr0: u64, mr1: u64, mr2: u64, mr3: u64) {
    // SAFETY: 调用者保证回复操作的安全条件。
    unsafe { sys::send(dest.erase(), info, mr0, mr1, mr2, mr3) };
}
