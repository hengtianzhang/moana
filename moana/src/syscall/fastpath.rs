// SPDX-License-Identifier: Apache-2.0
//! Call 与 `ReplyRecvCall` 的单核心 MCS 快速路径。

use core::ptr;

use moa_uapi::{CapRights, FrameOp, MessageInfo, Syscall, VSpaceOp};

use super::Invocation;
use crate::config::KernelConfig;
use crate::kernel::{CSpaceLookup, CapabilityKind, CapabilitySlot, KernelState, RawCap};
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
use crate::object::IrqHandlerCap;
use crate::object::{
    Endpoint, EndpointCap, FrameCap, IpiSignalCap, NotificationCap, Reply, ReplyCap, SchedContext,
    Tcb, TcbSlot, ThreadState, VSpaceCap,
};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum IpcPath {
    Slow,
    Invoke(*mut CapabilitySlot),
    Resume,
    Handoff { next: *mut Tcb, badge: u64, info: MessageInfo, registers: *const Tcb },
}

impl KernelState {
    /// 单条缓存行的操作沿用当前预算截止点及完整的页表权限检查。
    unsafe fn fast_cache_line<C: KernelConfig>(
        &mut self,
        thread: *mut Tcb,
        slot: *mut CapabilitySlot,
        target: &RawCap,
        info: MessageInfo,
    ) -> bool {
        use moa_sizes::Sizes;

        let label = info.label();
        let is_frame = target.is_kind(CapabilityKind::Frame);
        let cache = if is_frame {
            matches!(
                FrameOp::try_from(label),
                Some(
                    FrameOp::CleanData
                        | FrameOp::InvalidateData
                        | FrameOp::CleanInvalidateData
                        | FrameOp::UnifyInstruction
                )
            )
        } else if VSpaceCap::checked_from(target).is_some() {
            matches!(
                VSpaceOp::try_from(label),
                Some(
                    VSpaceOp::CleanData
                        | VSpaceOp::InvalidateData
                        | VSpaceOp::CleanInvalidateData
                        | VSpaceOp::UnifyInstruction
                )
            )
        } else {
            false
        };
        if !cache || info.nr_mrs() != 2 {
            return false;
        }
        // SAFETY: cache 已验证目标类型。消息字来自已保存的现场，
        // 小范围请求仍经过完整的映射校验。
        unsafe {
            let start = (*thread).frame.user.x[2];
            let end = (*thread).frame.user.x[3];
            if start >= end
                || (start ^ (end - 1))
                    >= u64::from(C::DCACHE_MAINTENANCE_STEP_BYTES).min(u64::SZ_4K)
            {
                return false;
            }
            let Ok(request) = Invocation::decode(thread, slot) else { return false };
            if is_frame {
                self.invoke_frame::<C>(&request).is_ok()
            } else {
                self.invoke_vspace::<C>(&request, VSpaceCap::unchecked_from(target)).is_ok()
            }
        }
    }

    /// 没有线程等待时直接累积通知位。唤醒涉及队列和预算，由慢路径完成。
    #[inline(always)]
    pub(crate) unsafe fn fast_signal<C: KernelConfig>(
        &mut self,
        current: *mut Tcb,
        address: u64,
    ) -> IpcPath {
        // SAFETY: 异常入口独占本核，当前线程的 CSpace 保活通知及其绑定。
        unsafe {
            let cspace = CSpaceLookup::new((*current).cap(TcbSlot::CSpace));
            let slot = cspace.find_slot(address);
            if slot.is_null() {
                return IpcPath::Slow;
            }
            let cap = &(*slot).cap;
            let kind = cap.kind_bits();
            if kind == CapabilityKind::IpiSignal.value() && self.topology.cpus.len() <= 64 {
                let signal = IpiSignalCap::unchecked_from(cap);
                if !signal.is_configured() {
                    return IpcPath::Invoke(slot);
                }
                let mask = signal.target_mask().read();
                if mask.is_power_of_two() {
                    self.send_ipi_to::<C>(signal, mask.trailing_zeros() as usize);
                    return IpcPath::Resume;
                }
            }
            if kind != CapabilityKind::Notification.value()
                || !cap.rights().contains(CapRights::WRITE)
            {
                return IpcPath::Invoke(slot);
            }
            let cap = NotificationCap::unchecked_from(cap);
            let notification = &mut *cap.notification();
            if !notification.waiters.head.is_null()
                || (!notification.bound.is_null()
                    && (*notification.bound).state == ThreadState::WaitRecv)
            {
                return IpcPath::Invoke(slot);
            }
            notification.badge |= cap.badge();
            notification.pending = true;
            IpcPath::Resume
        }
    }

    /// 端点没有等待中的接收者时，非阻塞发送可在原线程直接结束。
    #[inline(always)]
    pub(crate) unsafe fn fast_try_send(current: *mut Tcb, address: u64) -> bool {
        // SAFETY: 本核独占已验证的端点，无接收者时没有消息传递或队列更新。
        unsafe {
            let cspace = CSpaceLookup::new((*current).cap(TcbSlot::CSpace));
            let Some(slot) = cspace.find_slot(address).as_ref() else { return false };
            let cap = &slot.cap;
            if !cap.is_kind(CapabilityKind::Endpoint) || !cap.rights().contains(CapRights::WRITE) {
                return false;
            }
            let endpoint = EndpointCap::unchecked_from(cap).endpoint();
            (*endpoint).waiters.head.is_null() || (*endpoint).sending
        }
    }

    /// 通知可立即消费或非阻塞轮询为空时，当前线程继续使用同一个 SC。
    /// 需要排队、取消旧回复或唤醒发送者时，交给完整 IPC 路径。
    #[inline(always)]
    pub(crate) unsafe fn fast_receive(
        &mut self,
        thread: *mut Tcb,
        address: u64,
        syscall: Syscall,
    ) -> bool {
        // SAFETY: 当前运行线程独占寄存器现场。修改前核对能力与等待对象状态。
        unsafe {
            let cspace = CSpaceLookup::new((*thread).cap(TcbSlot::CSpace));
            let Some(slot) = cspace.find_slot(address).as_ref() else { return false };
            let cap = &slot.cap;
            if !cap.rights().contains(CapRights::READ) {
                return false;
            }
            let poll = matches!(syscall, Syscall::TryRecv | Syscall::TryRecvCall);
            let notification = match cap.kind() {
                Some(CapabilityKind::Notification) => {
                    let n = NotificationCap::unchecked_from(cap).notification();
                    if !(*n).bound.is_null() && (*n).bound != thread {
                        return false;
                    }
                    n
                },
                Some(CapabilityKind::Endpoint) => {
                    if matches!(syscall, Syscall::RecvCall | Syscall::TryRecvCall) {
                        let Some(slot) = cspace.find_slot((*thread).frame.user.x[6]).as_ref()
                        else {
                            return false;
                        };
                        let Some(reply) = ReplyCap::checked_from(&slot.cap) else {
                            return false;
                        };
                        if !(*reply.reply()).thread.is_null() {
                            return false;
                        }
                    }
                    let n = (*thread).notification;
                    if (n.is_null() || !(*n).pending)
                        && (*EndpointCap::unchecked_from(cap).endpoint()).sending
                    {
                        return false;
                    }
                    n
                },
                _ => return false,
            };
            if !notification.is_null() && (*notification).pending {
                self.take_signal(thread, notification);
                true
            } else if poll {
                (*thread).frame.user.x[0] = 0;
                true
            } else {
                false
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
            if (*sender).fault.label.is_some() {
                return IpcPath::Slow;
            }
            let cspace = CSpaceLookup::new((*sender).cap(TcbSlot::CSpace));
            let slot = cspace.find_slot(cap);
            if slot.is_null() {
                return IpcPath::Slow;
            }
            let target = &(*slot).cap;
            if MessageInfo::from(info).extra_caps() != 0 {
                return IpcPath::Invoke(slot);
            }
            if !target.can_call_endpoint() {
                #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
                if let Some(handler) = IrqHandlerCap::try_from_configured(target)
                    && MessageInfo::from(info).label() == moa_uapi::IrqHandlerOp::Ack.value()
                {
                    self.ack_irq::<C>(handler);
                    (*sender).frame.user.x[0] = 0;
                    (*sender).frame.user.x[1] = 0;
                    return IpcPath::Resume;
                }
                if let Some(frame) = FrameCap::checked_from(target)
                    && MessageInfo::from(info).label() == FrameOp::GetAddress.value()
                {
                    (*sender).frame.user.x[0] = 0;
                    (*sender).frame.user.x[1] = MessageInfo::new(0, 1).value();
                    (*sender).frame.user.x[2] = frame.physical();
                    return IpcPath::Resume;
                }
                if self.fast_cache_line::<C>(sender, slot, target, MessageInfo::from(info)) {
                    (*sender).frame.user.x[0] = 0;
                    (*sender).frame.user.x[1] = 0;
                    return IpcPath::Resume;
                }
                return IpcPath::Invoke(slot);
            }
            let target = EndpointCap::unchecked_from(target);
            let badge = target.badge();
            let endpoint = target.endpoint();
            let receiver = (*endpoint).waiters.head;
            if (*endpoint).sending || receiver.is_null() {
                return IpcPath::Invoke(slot);
            }
            if !(*receiver).sc.is_null()
                || !self.valid_vspace((*receiver).cap(TcbSlot::VSpace))
                || ((*receiver).priority < (*sender).priority
                    && !self.highest_priority((*receiver).priority))
                || (*receiver).domain != self.sched.domains.current
            {
                return IpcPath::Invoke(slot);
            }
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
            let (info, registers) =
                Self::handoff_message(sender, receiver, MessageInfo::from(info));
            (*receiver).state = ThreadState::Runnable;
            IpcPath::Handoff { next: receiver, badge, info, registers }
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
    pub(crate) unsafe fn fast_reply_recv(
        &mut self,
        server: *mut Tcb,
        cap: u64,
        info: u64,
        reply_cap: u64,
    ) -> Option<(*mut Tcb, MessageInfo, *const Tcb)> {
        // SAFETY: 入口契约保证对象、ASID 表和队列有效且由本实例独占。
        unsafe {
            if MessageInfo::from(info).extra_caps() != 0 {
                return None;
            }
            if (*server).fault.label.is_some() {
                return None;
            }
            let sc = (*server).sc;
            let reply = (*sc).reply;
            if reply.is_null() {
                return None;
            }
            let cspace = CSpaceLookup::new((*server).cap(TcbSlot::CSpace));
            let (endpoint_slot, reply_slot) = cspace.find_slot_pair(cap, reply_cap);
            if reply_slot.is_null() {
                return None;
            }
            let endpoint_cap = &(*endpoint_slot).cap;
            let reply_cap = &(*reply_slot).cap;
            if !endpoint_cap.permits(CapabilityKind::Endpoint, CapRights::READ)
                || !reply_cap.is_kind(CapabilityKind::Reply)
                || ReplyCap::unchecked_from(reply_cap).reply() != reply
            {
                return None;
            }
            if !(*server).notification.is_null() && (*(*server).notification).pending {
                return None;
            }
            let endpoint = EndpointCap::unchecked_from(endpoint_cap).endpoint();
            if (*endpoint).sending && !(*endpoint).waiters.head.is_null() {
                return None;
            }
            let caller = (*reply).thread;
            if caller.is_null() || (*reply).sc != sc || !(*reply).next.is_null() {
                return None;
            }
            if (*caller).fault.label.is_some()
                || !(*caller).sc.is_null()
                || !self.valid_vspace((*caller).cap(TcbSlot::VSpace))
                || !self.highest_priority((*caller).priority)
                || (*caller).domain != self.sched.domains.current
            {
                return None;
            }
            // 仅在可以直接追加时使用快速路径，避免在此路径遍历优先级队列。
            if !(*endpoint).waiters.tail.is_null()
                && (*(*endpoint).waiters.tail).priority < (*server).priority
            {
                return None;
            }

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
            (*endpoint).sending = false;

            Reply::pop(reply, sc, true);
            *reply = Reply { thread: server, ..Reply::new() };
            SchedContext::handoff(sc, server, caller);
            let (info, registers) = Self::handoff_message(server, caller, MessageInfo::from(info));
            (*caller).state = ThreadState::Runnable;
            Some((caller, info, registers))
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
