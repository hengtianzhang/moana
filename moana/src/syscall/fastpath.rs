// SPDX-License-Identifier: Apache-2.0
//! Call 与 `ReplyRecvCall` 的单核心 MCS 快速路径。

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
    /// 单条缓存行的操作沿用当前预算截止点及完整的页表权限检查。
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
        // SAFETY: 调用方已分辨 Frame 或 VSpace，缓存操作仍经过完整的映射校验。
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

    /// 没有线程等待时直接累积通知位。唤醒涉及队列和预算，由慢路径完成。
    #[inline(always)]
    pub(crate) unsafe fn fast_signal<C: KernelConfig>(
        &self,
        current: *mut Tcb,
        address: u64,
    ) -> IpcPath {
        // SAFETY: 异常入口独占本核，当前线程的 CSpace 保活通知及其绑定。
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
                    // 双组快路径最多写两次寄存器，已到截止点时交给调度出口。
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

    /// 端点没有等待中的接收者时，非阻塞发送可在原线程直接结束。
    #[inline(always)]
    pub(crate) unsafe fn fast_try_send<C: KernelConfig>(
        current: *mut Tcb,
        address: u64,
    ) -> IpcPath {
        // SAFETY: 本核独占已验证的端点，无接收者时没有消息传递或队列更新。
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

    /// 通知可立即消费或非阻塞轮询为空时，当前线程继续使用同一个 SC。
    /// 需要排队、取消旧回复或唤醒发送者时，返回完整 IPC 路径所需的目标。
    #[inline(always)]
    pub(crate) unsafe fn fast_receive<C: KernelConfig>(
        &mut self,
        thread: *mut Tcb,
        address: u64,
        syscall: Syscall,
    ) -> Option<ReceiveTarget> {
        // SAFETY: 当前运行线程独占寄存器现场。修改前核对能力与等待对象状态。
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

    /// 处理可原地回复的对象查询或把 Call 交付给等待中的被动服务端。
    ///
    /// 原地查询沿用当前 SC 和已经编程的预算截止点。回退前保持现场和对象不变。
    /// 短消息只传递寄存器，超过四个字时通过双方的 IPC buffer 复制其余部分。
    ///
    /// # Safety
    ///
    /// 当前线程的用户现场须已保存，调度上下文有效且预算定时器已设置。
    /// cap 和 info 来自当前线程的 x0 和 x1。
    #[inline(always)]
    pub(crate) unsafe fn fast_call<C: KernelConfig>(
        &mut self,
        sender: *mut Tcb,
        cap: u64,
        info: u64,
    ) -> IpcPath {
        // SAFETY: 入口契约保证所有可达对象有效且本核独占，提交前不修改对象。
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

            // 所有回退条件已检查。此后只提交已经验证的 IPC 和 SC 状态变更。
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

    /// 回复消息并进入接收等待，直接恢复 SC 链顶端的调用者。
    ///
    /// 所有回退发生在第一次状态修改之前，失败时仍可完整执行组合调用慢路径。
    ///
    /// # Safety
    ///
    /// 当前线程的用户现场须已保存，调度上下文有效且预算定时器已设置。
    /// 参数来自当前线程的 x0、x1 和 x6。
    #[inline(always)]
    pub(crate) unsafe fn fast_reply_recv<C: KernelConfig>(
        &mut self,
        server: *mut Tcb,
        cap: u64,
        info: u64,
        reply_cap: u64,
    ) -> Result<IpcHandoff, Option<ReplyReceiveTarget>> {
        // SAFETY: 入口契约保证对象、ASID 表和队列有效且由本实例独占。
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
            // SC 的链顶始终关联一个正在等待回复的调用者。
            let caller = (*reply).thread;
            if (*caller).fault.is_pending()
                || !(*caller).sc.is_null()
                || !self.highest_priority((*caller).priority)
                || (*caller).domain != self.sched.domains.current
            {
                return Err(Some(target));
            }
            // 仅在可以直接追加时使用快速路径，避免在此路径遍历优先级队列。
            if !(*endpoint).waiters.tail.is_null()
                && (*(*endpoint).waiters.tail).priority < (*server).priority
            {
                return Err(Some(target));
            }
            let Some(ttbr) = self.validated_mmu::<C, true>((*caller).cap(TcbSlot::VSpace)) else {
                return Err(Some(target));
            };

            // 所有回退条件已检查，开始提交回复和再次接收。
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

    /// 返回汇编从同一个现场读取 x2 至 x5。完整的四字前缀直接留在发送方，
    /// 部分前缀写入接收方现场，以保留其余寄存器。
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
