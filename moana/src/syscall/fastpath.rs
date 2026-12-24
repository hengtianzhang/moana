// SPDX-License-Identifier: Apache-2.0
//! This core's IPC, notification, and object call fast paths.

use core::ptr;

use moa_boot::PAGE_SIZE;
use moa_time::Tick;
use moa_uapi::{CapRights, FrameOp, IrqHandlerOp, MessageInfo, Syscall, VSpaceOp};

use crate::arch;
use crate::config::KernelConfig;
use crate::kernel::{CSpaceLookup, CapabilityKind, CapabilitySlot, KernelState, RawCap};
use crate::object::{
    Endpoint, EndpointCap, FrameCap, IpiSignalCap, IrqHandlerCap, Notification, NotificationCap,
    Reply, ReplyCap, SchedContext, Tcb, TcbSlot, ThreadState, VSpaceCap,
};

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct IpcHandoff {
    pub(crate) thread: *mut Tcb,
    pub(crate) badge: u64,
    pub(crate) info: MessageInfo,
    pub(crate) registers: *const Tcb,
    pub(crate) ttbr: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum IpcPath {
    Slow,
    Invoke(*mut CapabilitySlot),
    Resume,
    Handoff(IpcHandoff),
}

pub(crate) enum ReceiveTarget {
    LookupFailed(u64),
    Invalid(u64),
    Endpoint { endpoint: *mut Endpoint, reply: *mut Reply },
    Notification(*mut Notification),
}

pub(crate) struct ReplyReceiveTarget {
    pub(super) endpoint: *mut Endpoint,
    pub(super) reply: *mut Reply,
    pub(super) rights: CapRights,
}

impl KernelState {
    /// Operations on a single cache line reuse the current budget deadline and perform complete
    /// page table permission checks.
    #[inline(always)]
    unsafe fn fast_cache_line<C: KernelConfig>(
        &mut self,
        thread: *mut Tcb,
        target: &RawCap,
        info: MessageInfo,
        frame: bool,
    ) -> bool {
        if info.nr_mrs() != 2 {
            return false;
        }
        // SAFETY: The caller has already distinguished between Frame and VSpace. Cache operations
        // still undergo complete mapping validation.
        unsafe {
            let start = (*thread).frame.user.x[2];
            let end = (*thread).frame.user.x[3];
            if start >= end
                || (start ^ (end - 1)) >= u64::from(C::DCACHE_MAINTENANCE_STEP_BYTES).min(PAGE_SIZE)
            {
                return false;
            }
            let label = info.label();
            if frame {
                let Some(
                    operation @ (FrameOp::CleanData
                    | FrameOp::InvalidateData
                    | FrameOp::CleanInvalidateData
                    | FrameOp::UnifyInstruction),
                ) = FrameOp::try_from(label)
                else {
                    return false;
                };
                let cap = FrameCap::unchecked_from(target);
                return self
                    .maintain_frame_cache::<C, true>(thread, cap, operation, start, end)
                    .is_ok();
            }
            if let Some(operation) = VSpaceOp::try_from(label) {
                let cap = VSpaceCap::unchecked_from(target);
                return self
                    .maintain_vspace_cache::<C, true>(thread, cap, operation, start, end)
                    .is_ok();
            }
            false
        }
    }

    /// Directly accumulate notification bits when no threads are waiting. Waking involves queues
    /// and budget, handled by the slow path.
    #[inline(always)]
    pub(crate) unsafe fn fast_signal<C: KernelConfig>(
        &self,
        current: *mut Tcb,
        address: u64,
    ) -> IpcPath {
        // SAFETY: Exception entry has exclusive access to this core. The current thread's CSpace
        // keeps the notification and its binding alive.
        unsafe {
            if (*current).cache_progress.pending() {
                return IpcPath::Slow;
            }
            let cspace = CSpaceLookup::<C>::new((*current).cap(TcbSlot::CSpace));
            let slot = cspace.find_slot(address);
            if slot.is_null() {
                return IpcPath::Slow;
            }
            let cap = &(*slot).cap;
            let kind = cap.kind_bits();
            if kind == CapabilityKind::IpiSignal.value() {
                let signal = IpiSignalCap::unchecked_from(cap);
                if signal.is_configured() {
                    let groups = signal.group_count::<C>();
                    // The dual-group fast path writes registers at most twice, and when it reaches
                    // the deadline, it is handed off to the scheduler exit.
                    if groups == 1
                        || (groups == 2 && {
                            let deadline = self.context.timer.deadline();
                            deadline == Tick::MAX || arch::counter() < deadline
                        })
                    {
                        signal.signal::<C>();
                        return IpcPath::Resume;
                    }
                }
                return IpcPath::Invoke(slot);
            }
            if kind != CapabilityKind::Notification.value()
                || !cap.rights().contains(CapRights::WRITE)
            {
                return IpcPath::Invoke(slot);
            }
            let cap = NotificationCap::unchecked_from(cap);
            let notification = &mut *cap.notification::<C>();
            if notification.pending {
                notification.badge |= cap.badge();
                return IpcPath::Resume;
            }
            if !notification.waiters.head.is_null()
                || (!notification.bound.is_null()
                    && (*notification.bound).state == ThreadState::WaitRecv)
            {
                return IpcPath::Invoke(slot);
            }
            notification.badge = cap.badge();
            notification.pending = true;
            IpcPath::Resume
        }
    }

    /// If no receiver is waiting, a non-blocking send can complete immediately in the same thread.
    #[inline(always)]
    pub(crate) unsafe fn fast_try_send<C: KernelConfig>(
        current: *mut Tcb,
        address: u64,
    ) -> IpcPath {
        // SAFETY: This core exclusively owns a verified endpoint, with no message passing or queue
        // updates when no receiver is present.
        unsafe {
            if (*current).cache_progress.pending() {
                return IpcPath::Slow;
            }
            let cspace = CSpaceLookup::<C>::new((*current).cap(TcbSlot::CSpace));
            let slot = cspace.find_slot(address);
            if slot.is_null() {
                return IpcPath::Slow;
            }
            let cap = &(*slot).cap;
            if cap.permits(CapabilityKind::Endpoint, CapRights::WRITE) {
                let endpoint = EndpointCap::unchecked_from(cap).endpoint::<C>();
                if (*endpoint).waiters.head.is_null() || (*endpoint).sending {
                    return IpcPath::Resume;
                }
            }
            IpcPath::Invoke(slot)
        }
    }

    /// Notify the current thread to continue using the same SC when notifications can be consumed
    /// immediately or non-blocking polling is empty. Return the target requiring the full IPC path
    /// when queuing, canceling old replies, or waking up the sender.
    #[inline(always)]
    pub(crate) unsafe fn fast_receive<C: KernelConfig>(
        &mut self,
        thread: *mut Tcb,
        address: u64,
        syscall: Syscall,
    ) -> Option<ReceiveTarget> {
        // SAFETY: The currently running thread exclusively holds the register context. Before
        // modification, verify the capability and the wait object's state.
        unsafe {
            let cspace = CSpaceLookup::<C>::new((*thread).cap(TcbSlot::CSpace));
            let slot = cspace.find_slot(address);
            if slot.is_null() {
                return Some(ReceiveTarget::LookupFailed(address));
            }
            let cap = &(*slot).cap;
            let poll = matches!(syscall, Syscall::TryRecv | Syscall::TryRecvCall);
            let mut reply = ptr::null_mut();
            let (notification, endpoint) = if cap.permits(CapabilityKind::Endpoint, CapRights::READ)
            {
                let endpoint = EndpointCap::unchecked_from(cap).endpoint::<C>();
                if matches!(syscall, Syscall::RecvCall | Syscall::TryRecvCall) {
                    let reply_address = (*thread).frame.user.x[6];
                    let reply_slot = cspace.find_slot(reply_address);
                    if reply_slot.is_null() {
                        return Some(ReceiveTarget::LookupFailed(reply_address));
                    }
                    let Some(cap) = ReplyCap::checked_from(&(*reply_slot).cap) else {
                        return Some(ReceiveTarget::Invalid(reply_address));
                    };
                    reply = cap.reply::<C>();
                    if !(*reply).thread.is_null() {
                        return Some(ReceiveTarget::Endpoint { endpoint, reply });
                    }
                }
                ((*thread).notification, endpoint)
            } else if cap.permits(CapabilityKind::Notification, CapRights::READ) {
                let notification = NotificationCap::unchecked_from(cap).notification::<C>();
                if !(*notification).bound.is_null() && (*notification).bound != thread {
                    return Some(ReceiveTarget::Invalid(address));
                }
                (notification, ptr::null_mut())
            } else {
                return Some(ReceiveTarget::Invalid(address));
            };
            if !notification.is_null() && (*notification).pending {
                self.take_signal(thread, notification);
                None
            } else if poll && (endpoint.is_null() || !(*endpoint).sending) {
                (*thread).frame.user.x[0] = 0;
                None
            } else if endpoint.is_null() {
                Some(ReceiveTarget::Notification(notification))
            } else {
                Some(ReceiveTarget::Endpoint { endpoint, reply })
            }
        }
    }

    /// Handle an object query in place or deliver a Call to a waiting passive server.
    ///
    /// In-place queries reuse the current SC and its programmed budget deadline. Preserve the
    /// context and objects until fallback is ruled out.
    /// Short messages travel in registers. For messages longer than four words, copy the rest
    /// through the sender's and receiver's IPC buffers.
    ///
    /// # Safety
    ///
    /// The user context for the current thread must have been saved, the scheduling context must be
    /// valid, and the budget timer must be set.
    /// The current thread supplies cap in x0 and info in x1.
    #[inline(always)]
    pub(crate) unsafe fn fast_call<C: KernelConfig>(
        &mut self,
        sender: *mut Tcb,
        cap: u64,
        info: u64,
    ) -> IpcPath {
        // SAFETY: The entry contract guarantees that all reachable objects are valid and exclusive
        // to this core. Nothing modifies them before commit.
        unsafe {
            if (*sender).fault.is_pending() || (*sender).cache_progress.pending() {
                return IpcPath::Slow;
            }
            let cspace = CSpaceLookup::<C>::new((*sender).cap(TcbSlot::CSpace));
            let slot = cspace.find_slot(cap);
            if slot.is_null() {
                return IpcPath::Slow;
            }
            let target = &(*slot).cap;
            let info = MessageInfo::from(info);
            if info.extra_caps() != 0 {
                return IpcPath::Invoke(slot);
            }
            let kind = target.kind_bits();
            if kind != CapabilityKind::Endpoint.value() {
                let frame = kind == CapabilityKind::Frame.value();
                if frame && info.label() == FrameOp::GetAddress.value() {
                    let cap = FrameCap::unchecked_from(target);
                    (*sender).frame.user.x[0] = 0;
                    (*sender).frame.user.x[1] = MessageInfo::new(0, 1).value();
                    (*sender).frame.user.x[2] = cap.physical();
                    return IpcPath::Resume;
                }
                let resumed = if frame || kind == CapabilityKind::VSpace.value() {
                    self.fast_cache_line::<C>(sender, target, info, frame)
                } else if info.label() == IrqHandlerOp::Ack.value()
                    && let Some(handler) = IrqHandlerCap::try_from_configured(target)
                {
                    self.ack_irq::<C>(handler);
                    true
                } else {
                    false
                };
                if resumed {
                    (*sender).frame.user.x[0] = 0;
                    (*sender).frame.user.x[1] = 0;
                    return IpcPath::Resume;
                }
                return IpcPath::Invoke(slot);
            }
            let rights = target.rights();
            if !rights.contains(CapRights::WRITE) || !rights.allows_reply_chain() {
                return IpcPath::Invoke(slot);
            }
            let target = EndpointCap::unchecked_from(target);
            let badge = target.badge();
            let endpoint = target.endpoint::<C>();
            let receiver = (*endpoint).waiters.head;
            if (*endpoint).sending || receiver.is_null() {
                return IpcPath::Invoke(slot);
            }
            if !(*receiver).sc.is_null()
                || ((*receiver).priority < (*sender).priority
                    && !self.highest_priority((*receiver).priority))
                || (*receiver).domain != self.sched.domains.current
            {
                return IpcPath::Invoke(slot);
            }
            let Some(ttbr) = self.validated_mmu::<C, true>((*receiver).cap(TcbSlot::VSpace)) else {
                return IpcPath::Invoke(slot);
            };
            let reply = (*receiver).reply;
            if reply.is_null() {
                return IpcPath::Invoke(slot);
            }

            // All rollback conditions have been checked. Thereafter, only validated IPC and SC
            // state transitions are committed.
            (*endpoint).waiters.unlink(receiver, ptr::null_mut());
            (*receiver).wait_queue = ptr::null_mut();
            (*receiver).reply = ptr::null_mut();
            (*sender).state = ThreadState::WaitReply;
            (*sender).reply = reply;
            (*reply).thread = sender;

            let sc = (*sender).sc;
            Reply::push(reply, sc);
            SchedContext::handoff(sc, sender, receiver);
            let (info, registers) = Self::handoff_message(sender, receiver, info);
            (*receiver).state = ThreadState::Runnable;
            IpcPath::Handoff(IpcHandoff { thread: receiver, badge, info, registers, ttbr })
        }
    }

    /// Reply and wait to receive the next message. Resume the caller at the top
    /// of the SC chain directly.
    ///
    /// All fallback checks precede the first state change, so the slow path can still execute the
    /// entire combined operation.
    ///
    /// # Safety
    ///
    /// The user context for the current thread must have been saved, the scheduling context must be
    /// valid, and the budget timer must be set.
    /// Parameters come from the current thread's x0, x1, and x6.
    #[inline(always)]
    pub(crate) unsafe fn fast_reply_recv<C: KernelConfig>(
        &mut self,
        server: *mut Tcb,
        cap: u64,
        info: u64,
        reply_cap: u64,
    ) -> Result<IpcHandoff, Option<ReplyReceiveTarget>> {
        // SAFETY: Entry contract guarantees the object, ASID table, and queue are valid and
        // exclusively owned by this instance.
        unsafe {
            if MessageInfo::from(info).extra_caps() != 0 {
                return Err(None);
            }
            if (*server).fault.is_pending() {
                return Err(None);
            }
            let sc = (*server).sc;
            let reply = (*sc).reply;
            if reply.is_null() {
                return Err(None);
            }
            let cspace = CSpaceLookup::<C>::new((*server).cap(TcbSlot::CSpace));
            let (endpoint_slot, reply_slot) = cspace.find_slot_pair(cap, reply_cap);
            if reply_slot.is_null() {
                return Err(None);
            }
            let endpoint_cap = &(*endpoint_slot).cap;
            let Some(reply_cap) = ReplyCap::checked_from(&(*reply_slot).cap) else {
                return Err(None);
            };
            if !endpoint_cap.permits(CapabilityKind::Endpoint, CapRights::READ) {
                return Err(None);
            }
            let endpoint = EndpointCap::unchecked_from(endpoint_cap).endpoint::<C>();
            let target = ReplyReceiveTarget {
                endpoint,
                reply: reply_cap.reply::<C>(),
                rights: reply_cap.rights(),
            };
            if target.reply != reply
                || (!(*server).notification.is_null() && (*(*server).notification).pending)
                || (*endpoint).sending
            {
                return Err(Some(target));
            }
            // The top of the SC chain always points to a caller awaiting a response.
            let caller = (*reply).thread;
            if (*caller).fault.is_pending()
                || !(*caller).sc.is_null()
                || !self.highest_priority((*caller).priority)
                || (*caller).domain != self.sched.domains.current
            {
                return Err(Some(target));
            }
            // Use the fast path only when direct appending is possible, avoiding traversal of the
            // priority queue in this path.
            if !(*endpoint).waiters.tail.is_null()
                && (*(*endpoint).waiters.tail).priority < (*server).priority
            {
                return Err(Some(target));
            }
            let Some(ttbr) = self.validated_mmu::<C, true>((*caller).cap(TcbSlot::VSpace)) else {
                return Err(Some(target));
            };

            // All fallback checks have passed. Commit the reply and the next receive operation.
            (*caller).reply = ptr::null_mut();
            (*server).reply = reply;
            (*server).state = ThreadState::WaitRecv;
            (*server).wait_queue = Endpoint::wait_queue(endpoint);
            (*endpoint).waiters.insert_between(
                (*endpoint).waiters.tail,
                ptr::null_mut(),
                server,
                server,
            );
            Reply::pop(reply, sc, true);
            (*reply).reset(server);
            SchedContext::handoff(sc, server, caller);
            let (info, registers) = Self::handoff_message(server, caller, MessageInfo::from(info));
            (*caller).state = ThreadState::Runnable;
            Ok(IpcHandoff { thread: caller, badge: 0, info, registers, ttbr })
        }
    }

    /// The return assembly reads x2 through x5 from a single context. Leave a full four-word prefix
    /// in the sender's context. Copy a shorter prefix into the receiver's context to preserve the
    /// remaining registers.
    #[inline(always)]
    unsafe fn handoff_message(
        sender: *mut Tcb,
        receiver: *mut Tcb,
        info: MessageInfo,
    ) -> (MessageInfo, *const Tcb) {
        let requested = info.nr_mrs();
        unsafe {
            if requested == 0 {
                return (MessageInfo::new(info.label(), 0), receiver);
            }
            if requested > 4 {
                let length = Self::transfer_buffered(sender, receiver, requested);
                return (MessageInfo::new(info.label(), length), sender);
            }
            let registers = if requested == 4 {
                sender
            } else {
                Self::copy_message_registers(sender, receiver, requested);
                receiver
            };
            (MessageInfo::new(info.label(), requested), registers)
        }
    }
}
