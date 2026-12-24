// SPDX-License-Identifier: Apache-2.0
//! System call numbers and user-visible contracts.

use moa_types::repr_enum;

repr_enum! {
    /// System call numbers and the `AArch64` calling convention.
    ///
    /// Use `svc #0` with the full 64-bit syscall number in `x8`. The target capability selects the
    /// IPC operation. For kernel objects, its type and the request label select a method. Use
    /// [`Call`](Syscall::Call) for a reply or [`Send`](Syscall::Send) and
    /// [`TrySend`](Syscall::TrySend) for one-way invocations.
    ///
    /// Object methods and the `signal`, `wait`, `try_wait`, `reply` and `ipi_signal` wrappers reuse
    /// existing syscall numbers. The signatures below describe the ABI. User-space stubs may expose
    /// different Rust interfaces.
    ///
    /// # Registers
    ///
    ///| Register  | On entry                                                 | On receipt         |
    ///| --------- | -------------------------------------------------------- | ------------------ |
    ///| `x0`      | Send destination or receive source                       | Badge              |
    ///| `x1`      | [`MessageInfo`](crate::MessageInfo)                      | Message header     |
    ///| `x2`–`x5` | MR0–MR3, one `u64` per register                          | MR0–MR3            |
    ///| `x6`      | Reply capability where required                          | Preserved          |
    ///| `x7`      | Destination on combined send and receive                 | Preserved          |
    ///| `x8`      | Syscall number                                           | Preserved          |
    ///
    /// Both `TrySendRecvCall` and `TrySendRecv` take the source in `x0` and destination in `x7`.
    /// A notification returns only the [`Badge`](crate::Badge) in `x0`.
    ///
    /// A call preserves every register outside its result set, including unused argument registers,
    /// `x6`–`x30`, `SP` and FP/SIMD registers. Calls without results preserve all arguments. The
    /// kernel saves and restores the TLS base (`TPIDR_EL0`) with the thread. EL0 can read the
    /// thread's custom value from `TPIDRRO_EL0`.
    ///
    /// A [`Cap<T>`](crate::Cap) holds an address. The kernel checks the actual object type and
    /// rights. [`AnyObject`](crate::AnyObject) accepts any object, [`Waitable`](crate::Waitable)
    /// accepts endpoints and notifications, and [`Reply`](crate::Reply) identifies a reply object.
    ///
    /// # Messages
    ///
    /// From high to low, the header contains `label` (52 bits), `caps_unwrapped` (3), `extra_caps`
    /// (2) and `nr_mrs` (7). Applications choose their own labels. For object methods the request
    /// label selects the method and the reply label carries the [`ErrorCode`](crate::ErrorCode).
    ///
    /// Only the first `info.nr_mrs()` words are valid. This count includes the four register slots
    /// and cannot exceed 122. The caller's [`IpcBuffer`](crate::IpcBuffer) holds MR4–MR121 in
    /// `msg[4..122]` and up to three attached capability addresses in
    /// `caps_or_badges[0..extra_caps]`. The kernel leaves `msg[0..4]` untouched. Stubs that stage
    /// words there must copy them to or from `x2`–`x5`.
    ///
    /// A notification writes only the accumulated badge bits to `x0`. An empty nonblocking receive
    /// writes only zero to `x0`. In both cases `x1`–`x5` retain their previous values. Use an
    /// application badge convention to distinguish these cases from messages. A zero
    /// badge alone is ambiguous.
    ///
    /// # Errors
    ///
    /// IPC has no common integer error result. A failed capability lookup faults on blocking sends
    /// and receives. A nonblocking send silently drops the message. An invalid receive capability
    /// or insufficient receive rights can fault even on a nonblocking receive.
    ///
    /// For an invalid invocation slot, type or permission, `Call` can return an error reply.
    /// Without a reply channel the kernel discards the error. Object methods report error details
    /// in the message registers.
    ///
    /// # Blocking and scheduling
    ///
    /// Non-blocking message operations do not wait for delivery conditions to be met, including
    /// [`TrySend`](Syscall::TrySend), [`TryRecv`](Syscall::TryRecv), and
    /// [`TryRecvCall`](Syscall::TryRecvCall).
    /// Non-blocking receive may still enter fault handling. The name does not guarantee a fixed
    /// completion time.
    /// In both combined send and receive calls, only the send phase is nonblocking. The receive
    /// phase may block.
    /// Copying costs depend on the number of MRs and extra capabilities. Messages with up to four
    /// MRs and no extra capabilities satisfy the IPC fast path's data requirements. Eligibility
    /// also depends on capability, thread and scheduler state.
    ///
    /// # Syscall numbers and faults
    ///
    /// Syscall numbers are consecutive compile-time ABI constants starting at 0, independent of the
    /// board and kernel configuration.
    /// [`Syscall::COUNT`] is also the exclusive upper bound of the syscall numbers.
    ///
    /// [`Syscall::try_from`] returns `None` for out-of-range values. The kernel reports an unknown
    /// syscall fault to the thread's fault handler.
    /// Fault messages must carry `x0`–`x8`, PC, and SP. The exact layout is defined separately.
    /// The fault PC points to the `svc` instruction itself. Emulating the call normally requires
    /// advancing the resume PC by 4. Leaving it unchanged reexecutes the call.
    pub enum Syscall: u64, start = 0, step = 1 {
        /// Send a message, notification, or invoke an object.
        ///
        /// ```text
        /// pub fn send(dest: Cap<AnyObject>, info: MessageInfo, mr0: u64, mr1: u64, mr2: u64,
        ///     mr3: u64);
        /// ```
        ///
        /// `dest` (`x0`) specifies the destination, `info` (`x1`) describes the message,
        /// `mr0`–`mr3` (`x2`–`x5`) contain the first four message words. Additional message words
        /// and attached capability are as per the general convention.
        /// No return value. Parameter registers remain unchanged. Return does not indicate message
        /// delivery or object operation success.
        ///
        /// Sending can block, and the exact behavior is determined by the
        /// type of the `dest` object.
        ///
        /// On address path lookup failure for a target or attached capability, convert to a
        /// capability fault. When the target slot is empty, invalid type, or invalid permission,
        /// the operation error is discarded due to the absence of a reply channel.
        Send,
        /// Send a message, notification, or call object non-blocking.
        ///
        /// ```text
        /// pub fn try_send(dest: Cap<AnyObject>, info: MessageInfo, mr0: u64, mr1: u64, mr2: u64,
        ///     mr3: u64);
        /// ```
        ///
        /// `dest` (`x0`) specifies the destination, `info` (`x1`) and `mr0`–`mr3` (`x2`–`x5`)
        /// contain the transmission data. No return value. Parameter registers remain unchanged.
        /// Delivery of messages is not reported.
        ///
        /// Behavior is identical to [`Send`](Syscall::Send), but discards the message if the
        /// endpoint has no pending receiver and does not enqueue it for transmission.
        ///
        /// Both lookup failures and operation errors are silently discarded.
        TrySend,
        /// Receive messages or notifications without providing a reply target.
        ///
        /// `pub fn recv(src: Cap<Waitable>) -> (Badge, MessageInfo, u64, u64, u64, u64);`
        ///
        /// `src` (`x0`) specifies the source, which can be an endpoint or a notification. Return
        /// `(badge, info, mr0, mr1, mr2, mr3)` in registers `x0`–`x5`: when a message is received,
        /// `badge` is the badge of the sender's capability, `info` describes the message, and MRs
        /// contain the message content. When a notification is received, only `badge` is valid,
        /// holding the cumulative set of notification bits, while `x1`–`x5`
        /// retain their original values.
        ///
        /// When receiving on an endpoint, if the thread's notification has pending signals, it is
        /// processed first. Otherwise, the head element of the highest-priority send queue is
        /// taken. If neither is available, it is enqueued in the receive queue according to
        /// priority and blocked.
        /// If a [`Call`](Syscall::Call) is received, the message is still delivered, but the caller
        /// is not saved in the reply object. The caller is set to Inactive and cannot proceed with
        /// the normal reply from this call.
        ///
        /// On receiving a notification, block until a signal is received, return the bitwise OR of
        /// the badge values from each signal during the wait, and clear the notification state.
        ///
        /// Convert to capability fault when the capability path, type, or
        /// Read permission is invalid.
        Recv,
        /// Receive messages or notifications non-blocking without providing a reply object.
        ///
        /// `pub fn try_recv(src: Cap<Waitable>) -> (Badge, MessageInfo, u64, u64, u64, u64);`
        ///
        /// `src` (`x0`) specifies the source, which can be an endpoint or a notification.
        /// Return `(badge, info, mr0, mr1, mr2, mr3)`, located successively in `x0`–`x5`.
        /// When a message or notification is received, the meaning and valid range are the same as
        /// [`Recv`](Syscall::Recv).
        /// When no message or signal is present, set `badge` to zero and keep `x1`–`x5` unchanged.
        /// A zero `badge` may also result from valid messages or notifications, to be distinguished
        /// by the application's badge convention.
        ///
        /// Behavior is identical to [`Recv`](Syscall::Recv), but does not wait if no signal and no
        /// queued sender. Fails with capability fault when the capability path, type, or Read
        /// permission is invalid.
        TryRecv,
        /// Issue the request and wait for a reply.
        ///
        /// ```text
        /// pub fn call(dest: Cap<AnyObject>, info: MessageInfo, mr0: u64, mr1: u64, mr2: u64,
        ///     mr3: u64) -> (Badge, MessageInfo, u64, u64, u64, u64);
        /// ```
        ///
        /// `dest` (`x0`) specifies the call target, `info` (`x1`) and `mr0`–`mr3` (`x2`–`x5`)
        /// contain the request data.
        /// On receipt of a reply, return `(badge, info, mr0, mr1, mr2, mr3)` in `x0`–`x5`: `badge`
        /// is zero, `info` and MR contain the reply data. When invoking a kernel object, the
        /// `info.label()` in the reply indicates the operation result, with MR holding the result
        /// on success and error details on failure.
        ///
        /// Endpoint used for request-reply: waits for a receiver if none exists, delivers the
        /// message and then waits for a reply. When the peer is a passive server, lend out the
        /// scheduling context. Return it upon reply. In addition to the send permission, the
        /// endpoint cap must also have a `Grant` or `GrantReply` permission. Otherwise, the reply
        /// relationship cannot be established and the caller is set to Inactive.
        ///
        /// The kernel object executes a method based on its type and the requested `label`.
        /// Notifications and replies follow the sending semantics of the object itself, without
        /// establishing new request-reply relationships or waiting for peer responses.
        ///
        /// When address path lookup fails for a target or attached capability, convert it to a
        /// capability fault. All other operation errors are reported via reply.
        Call,
        /// Accepts a request and provides a reply object.
        ///
        /// ```text
        /// pub fn recv_call(src: Cap<Waitable>,
        ///     reply: Cap<Reply>) -> (Badge, MessageInfo, u64, u64, u64, u64);
        /// ```
        ///
        /// `src` (`x0`) specifies the source, `reply` (`x6`) specifies the reply object for the
        /// caller. Despite being the second argument, `reply` always goes in `x6`. Registers
        /// `x1`–`x5` carry no input. Return `(badge, info, mr0, mr1, mr2, mr3)`, located
        /// successively in `x0`–`x5`. On receiving a message, the meanings are the same as
        /// [`Recv`](Syscall::Recv). On receiving a notification, only `badge` is valid, and
        /// `x1`–`x5` retain their original values.
        ///
        /// Behavior is the same as [`Recv`](Syscall::Recv). When a [`Call`](Syscall::Call) is
        /// received, the caller is recorded in the reply, and the server then uses
        /// [`Send`](Syscall::Send) to respond to the reply. No reply relationship is established
        /// for ordinary sends.
        ///
        /// When receiving an endpoint, if the reply still has pending callers, first tear down the
        /// old reply relationship and set the old caller to Inactive. When receiving a
        /// notification, do not use reply.
        ///
        /// Error on receive source is handled by [`Recv`](Syscall::Recv), invalid reply is
        /// converted to capability fault.
        RecvCall,
        /// Receive requests non-blocking and provide reply objects.
        ///
        /// ```text
        /// pub fn try_recv_call(src: Cap<Waitable>,
        ///     reply: Cap<Reply>) -> (Badge, MessageInfo, u64, u64, u64, u64);
        /// ```
        ///
        /// `src` (`x0`) specifies the source, `reply` (`x6`) specifies the reply destination,
        /// `x1`–`x5` are not passed as inputs.
        /// Return `(badge, info, mr0, mr1, mr2, mr3)`, located successively in `x0`–`x5`.
        /// When a message or notification is received, the meaning and valid scope are the same as
        /// [`RecvCall`](Syscall::RecvCall).
        /// When no message or signal is received, set `badge` to zero and keep `x1`–`x5` unchanged.
        /// A zero `badge` does not generally indicate reception failure.
        ///
        /// Behaves identically to [`RecvCall`](Syscall::RecvCall), but does not wait if no message
        /// or signal is available. The reuse rules for reply and capability fault handling are
        /// identical. Non-blocking does not exempt these checks.
        TryRecvCall,
        /// Respond to the current request and receive the next request.
        ///
        /// ```text
        /// pub fn reply_recv_call(src: Cap<Waitable>, info: MessageInfo, mr0: u64, mr1: u64,
        ///     mr2: u64, mr3: u64, reply: Cap<Reply>) -> (Badge, MessageInfo, u64, u64, u64, u64);
        /// ```
        ///
        /// `src` (`x0`) specifies the source of the next reception, `info` (`x1`) and MR
        /// (`x2`–`x5`) contain the current reply content. `reply` (`x6`) is first used to reply to
        /// the current caller, then to save the next caller; `x7` is not involved in this call.
        /// Returns `(badge, info, mr0, mr1, mr2, mr3)`, placed in `x0`–`x5`, representing the
        /// result of the next received operation. The meanings and valid ranges are the same as
        /// [`RecvCall`](Syscall::RecvCall). On notification receipt, only `badge` is valid;
        /// `x1`–`x5` retain the input values from the send phase.
        ///
        /// One trap completion reply and the next receive with reply object. After returning the
        /// scheduling context, the passive server directly enters receive waiting state, without
        /// needing to use its own budget to return to user space and then invoke receive.
        ///
        /// No reply channel for reply error. Receive error handled by
        /// [`RecvCall`](Syscall::RecvCall).
        ReplyRecvCall,
        /// After a non-blocking send, receive a request and provide a reply object.
        ///
        /// ```text
        /// pub fn try_send_recv_call(src: Cap<Waitable>, info: MessageInfo, mr0: u64, mr1: u64,
        ///     mr2: u64, mr3: u64, reply: Cap<Reply>,
        ///     dest: Cap<AnyObject>) -> (Badge, MessageInfo, u64, u64, u64, u64);
        /// ```
        ///
        /// `src` (`x0`) specifies the source, `info` (`x1`) and MR (`x2`–`x5`) specify the transmit
        /// data. `reply` (`x6`) specifies the reply object to be used upon reception, `dest` (`x7`)
        /// specifies the send destination. Returns `(badge, info, mr0, mr1, mr2, mr3)`, placed in
        /// `x0`–`x5` respectively, representing the result of the receive phase. The meanings and
        /// valid ranges are the same as [`RecvCall`](Syscall::RecvCall). On notification receipt,
        /// only `badge` is valid; `x1`–`x5` retain the input values from the send phase.
        ///
        /// On a single arm trap, first attempt to send to `dest`, then receive from `src` and
        /// provide `reply`.
        /// Send does not wait for receiver, receiver may still block. Return value does not
        /// indicate whether send was successful.
        ///
        /// Composed send allows handing the current scheduling context to an endpoint receiver with
        /// no scheduling context.
        /// During the send phase, do not invoke `TCB`, `CNode`, `DomainControl`, `SchedControl`,
        /// `SchedContext`, `DebugContext`, `FpContext`, `PmuControl`, and `PmuContext`.
        ///
        /// Silently discard send errors. Treat receive errors as per
        /// [`RecvCall`](Syscall::RecvCall).
        TrySendRecvCall,
        /// Non-blocking send followed by receive, without providing a reply object.
        ///
        /// ```text
        /// pub fn try_send_recv(src: Cap<Waitable>, info: MessageInfo, mr0: u64, mr1: u64,
        ///     mr2: u64, mr3: u64,
        ///     dest: Cap<AnyObject>) -> (Badge, MessageInfo, u64, u64, u64, u64);
        /// ```
        ///
        /// `src` (`x0`) specifies the source, `info` (`x1`) and MR (`x2`–`x5`) specify the transmit
        /// data. `dest` is fixed in `x7`; `x6` is not involved in this call and cannot be used to
        /// pass `dest` in parameter order. Returns `(badge, info, mr0, mr1, mr2, mr3)`, placed in
        /// `x0`–`x5` respectively, representing the result of the receive phase. The meanings and
        /// valid ranges are the same as [`Recv`](Syscall::Recv). On notification receipt, only
        /// `badge` is valid; `x1`–`x5` retain the input values from the send phase.
        ///
        /// On a single entry, attempt to send first, then perform a receive without a reply object.
        /// Scheduling context transfer during the send phase is handled alongside
        /// [`TrySendRecvCall`](Syscall::TrySendRecvCall), with reception processed via
        /// [`Recv`](Syscall::Recv) and may still block. The return value does not indicate whether
        /// the send succeeded.
        ///
        /// Silently discard send errors. Treat receive errors as per [`Recv`](Syscall::Recv).
        TrySendRecv,
        /// Give up the remaining budget of the current refill.
        ///
        /// `pub fn yield_budget();`
        ///
        /// No parameters or return values. Parameter registers remain unchanged.
        ///
        /// Block until a later budget refill to indicate that work for this period is complete.
        /// This call gives up budget, not merely moving the current thread to the end
        /// of the same priority queue.
        YieldBudget,
    }
}
