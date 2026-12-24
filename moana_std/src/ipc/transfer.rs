//! Register interface for IPC and kernel object invocations.

use moa_uapi::{AnyObject, Cap, MessageInfo, Reply, Waitable};

use crate::sys::define_ipc;

define_ipc! {
    send
    /// Send a message or invoke a kernel object method without waiting for a reply.
    ///
    /// # Safety
    ///
    /// `info.nr_mrs().min(4)` must not exceed the number of MR arguments supplied. Write message
    /// words from MR4 onward and any attached capabilities to the bound IPC buffer first. The
    /// kernel must have exclusive access to a valid, initialized buffer. End all Rust borrows of
    /// the buffer before the call. Capability operations must preserve the invariants of live Rust
    /// allocations, references, and thread contexts.
    send, Send;
    ["x0" => dest: Cap<AnyObject>, "x1" => info: MessageInfo]
}

define_ipc! {
    send
    /// Send a message or invoke a kernel object method without blocking or waiting for a reply.
    ///
    /// # Safety
    ///
    /// Follow the requirements of [`send0`] for the corresponding MR count.
    try_send, TrySend;
    ["x0" => dest: Cap<AnyObject>, "x1" => info: MessageInfo]
}

define_ipc! {
    send
    /// Send a reply to the caller stored in the reply object.
    ///
    /// # Safety
    ///
    /// Follow the requirements of [`send0`]. Check the header against this function's MR argument
    /// count.
    /// The caller must maintain the reply relationship and its scheduling context invariants.
    reply, Send;
    ["x0" => dest: Cap<Reply>, "x1" => info: MessageInfo]
}

define_ipc! {
    recv
    /// Receive a message and return the badge, header, and the number of MRs
    /// specified in the function name.
    ///
    /// The header records the number of MRs actually delivered. Only the badge is valid for
    /// notifications.
    /// The kernel writes MR4 onward and any received capabilities to the buffer.
    /// See the specific behavior in [`moa_uapi::Syscall::Recv`].
    ///
    /// # Safety
    ///
    /// The kernel must have exclusive access to a valid, initialized buffer. End all Rust borrows
    /// of the buffer before the call. The receive path must identify a writable capability slot.
    /// Capability operations must preserve the invariants of live Rust allocations,
    /// references, and thread contexts.
    recv, Recv;
    ["x0" => src: Cap<Waitable>]
}

define_ipc! {
    recv
    /// Receive a message without blocking. If no message or signal is available,
    /// only the zero badge is valid.
    ///
    /// The application must define how to distinguish the possible meanings of a zero badge.
    ///
    /// # Safety
    ///
    /// Same as [`recv0`].
    try_recv, TryRecv;
    ["x0" => src: Cap<Waitable>]
}

define_ipc! {
    recv
    /// Receive a request and store the caller in the reply object.
    ///
    /// # Safety
    ///
    /// Same as [`recv0`]. The caller must maintain the reply relationship and its scheduling
    /// context invariants.
    recv_call, RecvCall;
    ["x0" => src: Cap<Waitable>, "x6" => reply: Cap<Reply>]
}

define_ipc! {
    recv
    /// Receive a request without blocking and store the caller in the reply object. The same parts
    /// of the result are valid as for [`try_recv0`].
    ///
    /// # Safety
    ///
    /// Same as [`recv_call0`].
    try_recv_call, TryRecvCall;
    ["x0" => src: Cap<Waitable>, "x6" => reply: Cap<Reply>]
}

define_ipc! {
    exchange
    /// Call an endpoint or kernel object. A typed capability can be passed via [`Cap::erase`].
    ///
    /// The first number in the function name counts MRs sent in registers. The second counts reply
    /// MRs retained.
    /// On reply, return the badge, message header, and the requested prefix of the MRs.
    /// For kernel objects, `info.label()` indicates the result of the operation.
    /// Notifications and reply objects use send semantics. Their return values do not represent
    /// replies.
    /// See the specific behavior in [`moa_uapi::Syscall::Call`].
    ///
    /// # Safety
    ///
    /// The request must meet the requirements of [`send0`] for this function's MR argument count.
    /// The reply must meet the receive requirements of [`recv0`].
    call _, Call;
    ["x0" => dest: Cap<AnyObject>, "x1" => info: MessageInfo]
}

define_ipc! {
    exchange
    /// Reply to the caller and receive the next request in a single SVC.
    ///
    /// The two numbers count message registers used for the reply and the
    /// receive operation, respectively.
    ///
    /// # Safety
    ///
    /// The reply must meet the requirements of [`reply0`] for this function's MR argument count.
    /// The receive operation must meet the safety requirements of [`recv_call0`].
    reply _recv_call, ReplyRecvCall;
    ["x0" => src: Cap<Waitable>, "x1" => info: MessageInfo, "x6" => reply: Cap<Reply>]
}

define_ipc! {
    exchange
    /// Try to send a message and then receive one in a single SVC. The receive operation may block.
    ///
    /// The two numbers count message registers used for sending and receiving, respectively. The
    /// return value describes the receive operation.
    ///
    /// # Safety
    ///
    /// The send operation must meet the requirements of [`send0`] for this function's MR argument
    /// count.
    /// The receive operation must meet the safety requirements of [`recv0`].
    try_send _recv, TrySendRecv;
    [
        "x0" => src: Cap<Waitable>,
        "x1" => info: MessageInfo,
        "x7" => dest: Cap<AnyObject>
    ]
}

define_ipc! {
    exchange
    /// Try to send a message and then receive a request in a single SVC, storing the
    /// caller in the reply object.
    ///
    /// The two numbers count message registers used for sending and receiving, respectively. The
    /// receive operation may block.
    ///
    /// # Safety
    ///
    /// The send operation must meet the requirements of [`send0`] for this function's MR argument
    /// count.
    /// The receive operation must meet the safety requirements of [`recv_call0`].
    try_send _recv_call, TrySendRecvCall;
    [
        "x0" => src: Cap<Waitable>,
        "x1" => info: MessageInfo,
        "x6" => reply: Cap<Reply>,
        "x7" => dest: Cap<AnyObject>
    ];
    full_input [
        #[expect(clippy::too_many_arguments, reason = "the full call maps arguments to x0 through x7")]
    ]
}
