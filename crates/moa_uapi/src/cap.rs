//! Capability addresses and zero-sized Rust type markers.
//!
//! A marker describes the expected object type or the set of types an interface accepts.
//! [`Waitable`], [`SchedBindable`] and [`AnyObject`] represent sets of types. They have no kernel
//! objects of their own.
//!
//! Changing a marker leaves the address, underlying object and access rights unchanged. The kernel
//! checks the capability when the caller uses it.

use core::fmt;
use core::hash::{Hash, Hasher};
use core::marker::PhantomData;

macro_rules! cap_markers {
    ($($(#[$meta:meta])* $name:ident,)+) => {
        $(
            $(#[$meta])*
            #[derive(Debug)]
            pub enum $name {}
        )+
    };
}

/// Shared definitions for the ABI marker types and kernel object tags. Declaration order
/// corresponds to the numbering of the current kernel tag.
#[doc(hidden)]
#[macro_export]
macro_rules! object_capabilities {
    ($define:ident) => {
        $define! {
            /// Physical memory available for retyping.
            ///
            /// See [`UntypedOp`](crate::UntypedOp) for supported operations.
            Untyped,
            /// A node containing capability slots.
            ///
            /// See [`CNodeOp`](crate::CNodeOp) for supported operations.
            CNode,
            /// Thread Control Block.
            ///
            /// See [`TcbOp`](crate::TcbOp) for supported operations.
            Tcb,
            /// A hardware debugging context bindable to a thread.
            ///
            /// See [`DebugContextOp`](crate::DebugContextOp) for supported operations.
            DebugContext,
            /// Thread's FP/SIMD register context.
            ///
            /// See [`FpContextOp`](crate::FpContextOp) for supported operations.
            FpContext,
            /// Synchronous IPC rendezvous point.
            ///
            /// The endpoint does not have an object method label. The message label is interpreted
            /// by the application protocol. Send and call via `Cap::erase()` as a syscall target,
            /// receive via `into()` converted to `Cap<Waitable>`. These conversions only modify
            /// Rust tags. Actual permissions are still enforced by the kernel.
            ///
            /// Sending requires [`CapRights::WRITE`](crate::CapRights::WRITE) and receiving
            /// requires [`CapRights::READ`](crate::CapRights::READ).
            /// Passing a capability also requires sending the cap with Grant permission.
            /// Establishing a Call reply relationship requires Grant or `GrantReply`.
            /// `GrantReply` allows only the establishment of reply relationships and does not
            /// permit capability transfer.
            /// Mint can set a new badge on a source capability with a zero badge, copy preserves
            /// the badge, and permissions can only be weakened.
            ///
            /// - [`Syscall::Send`](crate::Syscall::Send) delivers to the highest-priority waiting
            ///   receiver or queues the sender in priority order. Equal priorities follow arrival
            ///   order. The sender keeps its scheduling context.
            /// - [`Syscall::TrySend`](crate::Syscall::TrySend):
            ///   Deliver if a receiver is waiting. Otherwise discard the message. Neither case
            ///   returns delivery status.
            /// - [`Syscall::Call`](crate::Syscall::Call): Wait for receiver, deliver then wait for
            ///   reply.
            ///   The reply is established only when the receiver provides a Reply and the sent cap
            ///   has Grant or `GrantReply`. Otherwise, the message is still delivered, but the
            ///   caller enters Inactive. A passive receiver may borrow the caller's SC.
            /// - [`Recv`](crate::Syscall::Recv) and [`TryRecv`](crate::Syscall::TryRecv): First
            ///   retrieve a pending signal bound to a Notification, otherwise select the sender
            ///   with the highest priority from the head of the queue.
            ///   Neither provides a Reply, making it impossible to complete the normal Call reply
            ///   protocol.
            /// - [`RecvCall`](crate::Syscall::RecvCall),
            ///   [`TryRecvCall`](crate::Syscall::TryRecvCall): Handles reception according to the
            ///   same reception rules and establishes the call relationship by storing the Reply
            ///   specified in `x6`.
            ///
            /// The order of syscall invocation, scheduling context transfer rules, and whether
            /// waiting is performed are specified by their respective contracts.
            /// Message delivery does not guarantee that the receiving thread will run immediately,
            /// and must still comply with budget and scheduling conditions.
            ///
            /// Receive badge from sender Endpoint capability. The number of valid MRs is determined
            /// by the reply `MessageInfo`.
            /// A message holds at most 122 words, including the first four register words. The rest
            /// occupy `msg[4..122]`.
            /// When either party lacks an IPC buffer accessible in the corresponding direction, the
            /// message is delivered only to the available register portion.
            ///
            /// Up to three capabilities are processed in order. If the attached endpoint points to
            /// the same object as the current communication, the kernel writes only its badge into
            /// `caps_or_badges[i]` of the receive buffer and sets the corresponding bit in
            /// `caps_unwrapped`, without consuming a receive capability slot.
            /// The receive path specifies just one empty slot for deriving other capabilities, so
            /// at most one capability can be installed per message.
            /// Stop further capability processing when no derivation is possible or no available
            /// reception slot is available. Message data can still be delivered, `extra_caps`
            /// indicates the number of processed prefixes, and capability transfer should not be
            /// treated as an all-or-nothing transaction.
            ///
            /// IPC does not use `ErrorCode` for uniform error return. Fault detection, invalid
            /// permission, and non-blocking send drops adhere to syscall contract.
            /// Final deletion of an Endpoint cancels its queued IPC;
            /// [`CancelBadgedSends`](crate::CNodeOp::CancelBadgedSends) allows cancellation of
            /// queued sends by badge.
            /// Copy amount is limited by message length, queue operations are affected by the
            /// number of waiting threads, and blocking waits have no fixed upper time limit.
            Endpoint,
            /// Asynchronous notification object, accumulating 64-bit badge flags.
            ///
            /// Notification has no object method label.
            /// Sending requires [`CapRights::WRITE`](crate::CapRights::WRITE) and receiving
            /// requires [`CapRights::READ`](crate::CapRights::READ). The checks ignore Grant and
            /// `GrantReply`.
            /// Mint can establish a new badge with zero badge source capability, and subsequent
            /// copies share the same notification state.
            ///
            /// Use [`Send`](crate::Syscall::Send) or [`TrySend`](crate::Syscall::TrySend) for this
            /// capability, i.e., send a signal. Typically via `MessageInfo::new(0, 0)` with zero
            /// MR. Signals use only the cap's badge, without transferring messages or carrying
            /// capabilities. Sending does not wait for reception. Enter a pending state when no
            /// waiters are present. Upon retransmission, bitwise OR the badge into the existing
            /// value. When waiters are present, wake the thread at the head of the highest-priority
            /// queue, and for equal priority, order by arrival sequence. A Call to Notification
            /// performs only the sending behavior and does not establish a new reply relationship.
            ///
            /// [`Syscall::Recv`](crate::Syscall::Recv) reads and clears the pending state, waiting
            /// in queue if no signal is present; [`Syscall::TryRecv`](crate::Syscall::TryRecv) does
            /// not wait, returning zero if no signal is available.
            /// Both only write `x0`, and `x1`–`x5` remain unchanged. The effective signal for zero
            /// badge still alters the notification state and wakes the thread, so zero cannot
            /// generally be used as a failure indicator. Duplicate signals are merged. Exact counts
            /// are not recorded.
            /// The receive syscall with a Reply can also wait for a Notification, but it does not
            /// use the Reply to preserve call relationships.
            ///
            /// [`TcbOp::BindNotification`](crate::TcbOp::BindNotification) can bind it to a thread.
            /// After binding, only the binding thread can directly receive it. Other threads, even
            /// if holding a Read capability, will fail when attempting to receive, as the receive
            /// operation will transition to a capability fault. Signals can wake up an endpoint's
            /// receive wait, but cannot interrupt its call reply wait.
            /// [`SchedContextOp::Bind`](crate::SchedContextOp::Bind) may additionally bind a SC,
            /// lending available budget when waking a thread without a SC. It returns the budget
            /// according to reception rules upon subsequent blocking. These bindings respectively
            /// indicate ownership and budget origin, and are not mutually exclusive.
            ///
            /// Interrupt handler reports interrupts via a Notification with a badge, while device
            /// state and Ack are still handled by the driver.
            /// Finally, unbind and cancel the notification wait for object deletion. Queue
            /// operations and scheduling state affect execution time. Non-blocking sends do not
            /// guarantee a fixed return time to user space.
            Notification,
            /// Response object containing a single call relationship and
            /// scheduling context borrow chain.
            ///
            /// Reply is a standalone kernel object that can be created from Untyped and has no
            /// object method label. Multiple Reply capability references point to the same object
            /// and share the current call context. Copying a Rust `Cap<Reply>` only copies the
            /// address. The receiver provides this object via
            /// [`RecvCall`](crate::Syscall::RecvCall) and other reply-bearing syscalls. The kernel
            /// records the caller upon receiving a Call or faulting call. Ordinary sends do not
            /// establish a reply relationship. Receiving an Endpoint via a Reply from a previous
            /// caller will first cancel the old relationship and make the old caller Inactive. Even
            /// if the current non-blocking receive does not receive a new request, the original
            /// call relationship cannot be retained.
            ///
            /// Use [`Send`](crate::Syscall::Send) or [`TrySend`](crate::Syscall::TrySend) for Reply
            /// to deliver the message to the recorded caller waiting for a reply, then consume this
            /// reply relationship. Message label is interpreted by the application reply protocol.
            /// Regular reply reception sets the badge to zero. No operation if no pending reply
            /// caller. Does not wait for future callers, nor reports "reply not exists". Can the
            /// Grant permission control of Reply transfer attached capability? Other `CapRights`
            /// bits do not restrict the reply operation. Normal replies reuse the Endpoint's
            /// message length and single receive slot rule, but do not expand the Endpoint badge.
            /// Fault replies are interpreted according to the corresponding fault protocol and may
            /// restore registers or halt the thread. They cannot be treated
            /// as ordinary IPC payloads.
            ///
            /// When replying and the caller has no other SCs in the SC borrowing chain, return the
            /// borrowed SC.
            /// Out-of-order replies, cancellation of relationships, or re-binding a SC may affect
            /// the return path, and any Reply Send cannot be considered conditionally returned.
            /// Using a Call for Reply only performs the reply and does not establish a new
            /// request-reply relationship.
            /// Passive servers typically use
            /// [`Syscall::ReplyRecvCall`](crate::Syscall::ReplyRecvCall) to complete the reply and
            /// receive in a single trap, avoiding the need to return to SC and potentially missing
            /// budget for the next user space call.
            ///
            /// When the last Reply capability is deleted, cancel pending calls or receptions on the
            /// object, but do not delete the TCBs of both communication parties.
            /// The length of the reply affects copy time. The actual execution order after reply is
            /// determined by SC, priority, and scheduling domain.
            Reply,
            /// Control capability for configuring CPU time budgets.
            ///
            /// See [`SchedControlOp`](crate::SchedControlOp) for supported operations.
            SchedControl,
            /// Scheduling budget and refill state.
            ///
            /// See [`SchedContextOp`](crate::SchedContextOp) for supported operations.
            SchedContext,
            /// Configure control capability for the scheduler domain.
            ///
            /// See [`DomainControlOp`](crate::DomainControlOp) for supported operations.
            DomainControl,
            /// Acquire the control capability of the interrupt handler capability.
            ///
            /// See [`IrqControlOp`](crate::IrqControlOp) for supported operations.
            IrqControl,
            /// Capability for handling specific interrupt.
            ///
            /// Created via [`Retype`](crate::UntypedOp::Retype), enabled by
            /// [`IrqControlOp::ConfigureHandler`](crate::IrqControlOp::ConfigureHandler). When the
            /// last capability is deleted, the kernel unbinds the notification and releases the
            /// INTID hold state. General interrupts are masked by the kernel. LPIs are masked by
            /// the driver before the device vector is established. See
            /// [`IrqHandlerOp`](crate::IrqHandlerOp) for supported operations.
            IrqHandler,
            /// Capability to send a specified interprocessor interrupt (IPI) to a
            /// fixed set of logical CPUs.
            ///
            /// Created via [`Retype`](crate::UntypedOp::Retype), enabled via
            /// [`ConfigureIpiSignal`](crate::IrqControlOp::ConfigureIpiSignal).
            /// Fix interrupt number and target set during configuration.
            /// Sent to online or suspended kernels in the set.
            /// `IpiSignal` has no object method label and does not use the four-bit `CapRights`
            /// mask.
            /// Copies of the capability retain the same target set and interrupt number. Multiple
            /// target groups share backing storage.
            /// The receiver's handler retrieves work independently.
            /// Revoking the backing Untyped capability removes these capabilities. Once the last
            /// copy is deleted, the backing storage can be reused.
            ///
            /// Use [`Send`](crate::Syscall::Send) or [`TrySend`](crate::Syscall::TrySend) on a
            /// capability to send an IPI. Typically invoke with `MessageInfo::new(0, 0)` and zero
            /// MR. Message label and MR are not passed as interrupt parameters, no capability or
            /// badge is attached, no waiting for remote processing or acknowledgment is performed.
            /// A Call only triggers sending, without establishing a remote reply relationship. When
            /// the same interrupt is re-triggered on the same core, the interrupt controller may
            /// coalesce the trigger.
            ///
            /// Interrupt triggering does not replace the publish protocol for shared data.
            /// Interprocessor communication still requires agreed-upon memory ordering, cache
            /// coherence, and acknowledgment mechanisms.
            /// Capability lookup and call errors are handled according to syscall contract.
            /// Register write overhead and remote response time must be evaluated separately.
            IpiSignal,
            /// Control capability for configuring ASID pool.
            ///
            /// See [`AsidControlOp`](crate::AsidControlOp) for supported operations.
            AsidControl,
            /// Pool for allocating address space identifiers.
            ///
            /// Created via [`Retype`](crate::UntypedOp::Retype), enabled by
            /// [`AsidControlOp::ConfigurePool`](crate::AsidControlOp::ConfigurePool). See
            /// [`AsidPoolOp`](crate::AsidPoolOp) for supported operations.
            AsidPool,
            /// Root page table representing the address space.
            ///
            /// See [`VSpaceOp`](crate::VSpaceOp) for supported operations.
            VSpace,
            /// Non-root level page table.
            ///
            /// See [`PageTableOp`](crate::PageTableOp) for supported operations.
            PageTable,
            /// One page of physical memory.
            ///
            /// See [`FrameOp`](crate::FrameOp) for supported operations.
            Frame,
            /// This core and the entire system's power management capability.
            ///
            /// Each core's root task obtains full privileges from the initial
            /// [`PowerControl`](crate::InitialCap::PowerControl).
            /// Create a copy or mint of a replica derived from the intersection of source
            /// permissions and the requested mask.
            /// Method grouping see [`required_right`](crate::PowerControlOp::required_right).
            PowerControl,
            /// This core's performance counter configuration permission.
            ///
            /// Each root task is granted this capability and receives the
            /// [`PmuControlOp`](crate::PmuControlOp) operation.
            PmuControl,
            /// A `PMUv3` counter context configured by a control capability for one thread on this
            /// core or for the whole core.
            ///
            /// See [`PmuContextOp`](crate::PmuContextOp) for supported operations.
            PmuContext,
        }
    };
}

object_capabilities!(cap_markers);

// The Rust interface accepts capability types without introducing new kernel object types.
cap_markers! {
    /// Accepts a source capability of type: [`Endpoint`] or [`Notification`].
    Waitable,
    /// Scheduling context binds to the capability category of the target: [`Tcb`] or
    /// [`Notification`].
    SchedBindable,
    /// Capability category for arbitrary objects, used as target for
    /// sending or invoking operations.
    AnyObject,
}

/// Address in the caller's capability space occupies a 64-bit word.
///
/// `T` represents the expected object type from the caller, does not retain the Rust object, and
/// does not verify capability validity or entitlement to required privileges. The kernel always
/// verifies the capability path, the actual object type, and permissions. Copying this value only
/// copies the address. It does not derive a kernel capability nor does it keep the target object
/// alive. The same integer in different capability spaces may point to different objects.
#[repr(transparent)]
pub struct Cap<T> {
    val: u64,
    marker: PhantomData<fn() -> T>,
}

impl<T> Cap<T> {
    /// Construct a full 64-bit capability address without verifying target type or permissions.
    ///
    /// Capability category conversion uses `into()`. This method accepts only `u64` addresses.
    #[inline(always)]
    pub const fn from(val: u64) -> Self {
        Self { val, marker: PhantomData }
    }

    /// Return the capability address.
    #[inline(always)]
    pub const fn value(self) -> u64 {
        self.val
    }

    /// Remove specific object type tags to enable sending and calling operations on any object.
    #[inline(always)]
    pub const fn erase(self) -> Cap<AnyObject> {
        Cap::from(self.val)
    }
}

impl<T> Copy for Cap<T> {}

impl<T> Clone for Cap<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> fmt::Debug for Cap<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Cap").field(&self.val).finish()
    }
}

impl<T> PartialEq for Cap<T> {
    fn eq(&self, other: &Self) -> bool {
        self.val == other.val
    }
}

impl<T> Eq for Cap<T> {}

impl<T> Hash for Cap<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.val.hash(state);
    }
}

impl From<Cap<Endpoint>> for Cap<Waitable> {
    fn from(cap: Cap<Endpoint>) -> Self {
        Self::from(cap.value())
    }
}

impl From<Cap<Notification>> for Cap<Waitable> {
    fn from(cap: Cap<Notification>) -> Self {
        Self::from(cap.value())
    }
}

impl From<Cap<Tcb>> for Cap<SchedBindable> {
    fn from(cap: Cap<Tcb>) -> Self {
        Self::from(cap.value())
    }
}

impl From<Cap<Notification>> for Cap<SchedBindable> {
    fn from(cap: Cap<Notification>) -> Self {
        Self::from(cap.value())
    }
}
