// SPDX-License-Identifier: Apache-2.0
//! Call 与 `ReplyRecvCall` 的单核心 MCS 快速路径。

use core::ptr;

use moa_uapi::{CapRights, FrameOp, MessageInfo, Syscall};

use crate::config::KernelConfig;
use crate::kernel::{
    CapAddress, CapabilityKind, CapabilitySlot, KernelState, lookup_ipc_pair, slot_lookup,
};
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
use crate::object::IrqHandlerCap;
use crate::object::{
    Endpoint, FrameCap, IpiSignalCap, Notification, Reply, SchedulingContext, Tcb, TcbSlot,
    ThreadState,
};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum IpcPath {
    Slow,
    Invoke(*mut CapabilitySlot),
    Resume,
    Handoff { next: *mut Tcb, badge: u64, info: MessageInfo, registers: *const Tcb },
}

impl KernelState {
    /// 没有线程等待时直接累积通知位。唤醒涉及队列和预算，由慢路径完成。
    #[inline(always)]
    pub(crate) unsafe fn fast_signal<C: KernelConfig>(
        &mut self,
        current: *mut Tcb,
        address: u64,
    ) -> IpcPath {
        // SAFETY: 异常入口独占本核，当前线程的 CSpace 保活通知及其绑定。
        unsafe {
            let lookup = slot_lookup((*current).cap(TcbSlot::CSpace));
            let slot = lookup(address);
            if slot.is_null() {
                return IpcPath::Slow;
            }
            let cap = &(*slot).cap;
            let kind = cap.kind_bits();
            if kind == CapabilityKind::IpiSignal.value() && self.topology.cpus.len() <= 64 {
                let signal = IpiSignalCap::from_raw_unchecked(cap);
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
            let notification = &mut *CapAddress::pointer::<Notification>(cap);
            if !notification.waiters.head.is_null()
                || (!notification.bound.is_null()
                    && (*notification.bound).state == ThreadState::Receiving)
            {
                return IpcPath::Invoke(slot);
            }
            notification.badge |= cap.data();
            notification.pending = true;
            IpcPath::Resume
        }
    }

    /// 端点没有等待中的接收者时，非阻塞发送可在原线程直接结束。
    #[inline(always)]
    pub(crate) unsafe fn fast_try_send(current: *mut Tcb, address: u64) -> bool {
        // SAFETY: 本核独占已验证的端点，无接收者时没有消息传递或队列更新。
        unsafe {
            let lookup = slot_lookup((*current).cap(TcbSlot::CSpace));
            let Some(slot) = lookup(address).as_ref() else { return false };
            let cap = &slot.cap;
            if !cap.is_kind(CapabilityKind::Endpoint) || !cap.rights().contains(CapRights::WRITE) {
                return false;
            }
            let endpoint = CapAddress::pointer::<Endpoint>(cap);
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
            let lookup = slot_lookup((*thread).cap(TcbSlot::CSpace));
            let Some(slot) = lookup(address).as_ref() else { return false };
            let cap = &slot.cap;
            if !cap.rights().contains(CapRights::READ) {
                return false;
            }
            let poll = matches!(syscall, Syscall::TryRecv | Syscall::TryRecvCall);
            let notification = match cap.kind() {
                Some(CapabilityKind::Notification) => {
                    let n = CapAddress::pointer::<Notification>(cap);
                    if !(*n).bound.is_null() && (*n).bound != thread {
                        return false;
                    }
                    n
                },
                Some(CapabilityKind::Endpoint) => {
                    if matches!(syscall, Syscall::RecvCall | Syscall::TryRecvCall) {
                        let Some(slot) = lookup((*thread).frame.user.x[6]).as_ref() else {
                            return false;
                        };
                        let reply = &slot.cap;
                        if !reply.is_kind(CapabilityKind::Reply)
                            || !(*CapAddress::pointer::<Reply>(reply)).thread.is_null()
                        {
                            return false;
                        }
                    }
                    let n = (*thread).notification;
                    if (n.is_null() || !(*n).pending)
                        && (*CapAddress::pointer::<Endpoint>(cap)).sending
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
    pub(crate) unsafe fn fast_call<C: KernelConfig, const RAM_BASE: u64>(
        &mut self,
        sender: *mut Tcb,
        cap: u64,
        info: u64,
    ) -> IpcPath {
        // SAFETY: 入口契约保证所有可达对象有效且本核独占，提交前不修改对象。
        unsafe {
            if (*sender).fault != 0 {
                return IpcPath::Slow;
            }
            let lookup = slot_lookup((*sender).cap(TcbSlot::CSpace));
            let slot = lookup(cap);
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
                if let Some(frame) = FrameCap::try_from_raw(target)
                    && MessageInfo::from(info).label() == FrameOp::GetAddress.value()
                {
                    (*sender).frame.user.x[0] = 0;
                    (*sender).frame.user.x[1] = MessageInfo::new(0, 1).value();
                    (*sender).frame.user.x[2] = frame.physical();
                    return IpcPath::Resume;
                }
                if self.fast_cache_line::<C, RAM_BASE>(
                    sender,
                    slot,
                    target,
                    MessageInfo::from(info),
                ) {
                    (*sender).frame.user.x[0] = 0;
                    (*sender).frame.user.x[1] = 0;
                    return IpcPath::Resume;
                }
                return IpcPath::Invoke(slot);
            }
            let badge = target.data();
            let endpoint = CapAddress::pointer::<Endpoint>(target);
            let receiver = (*endpoint).waiters.head;
            if (*endpoint).sending || receiver.is_null() {
                return IpcPath::Invoke(slot);
            }
            if !(*receiver).sc.is_null()
                || !self.valid_vspace((*receiver).cap(TcbSlot::VSpace))
                || ((*receiver).priority < (*sender).priority
                    && !self.highest_priority((*receiver).priority))
                || (*receiver).domain != self.sched.domain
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
            (*sender).state = ThreadState::Calling;
            (*sender).reply = reply;
            (*reply).thread = sender;

            let sc = (*sender).sc;
            Reply::push(reply, sc);
            SchedulingContext::handoff(sc, sender, receiver);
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
            if (*server).fault != 0 {
                return None;
            }
            let sc = (*server).sc;
            let reply = (*sc).reply;
            if reply.is_null() {
                return None;
            }
            let (endpoint_cap, reply_cap) =
                lookup_ipc_pair((*server).cap(TcbSlot::CSpace), cap, reply_cap)?;
            if !endpoint_cap.permits(CapabilityKind::Endpoint, CapRights::READ)
                || !reply_cap.is_kind(CapabilityKind::Reply)
                || CapAddress::pointer::<Reply>(reply_cap) != reply
            {
                return None;
            }
            if !(*server).notification.is_null() && (*(*server).notification).pending {
                return None;
            }
            let endpoint = CapAddress::pointer::<Endpoint>(endpoint_cap);
            if (*endpoint).sending && !(*endpoint).waiters.head.is_null() {
                return None;
            }
            let caller = (*reply).thread;
            if caller.is_null() || (*reply).sc != sc || !(*reply).next.is_null() {
                return None;
            }
            if (*caller).fault != 0
                || !(*caller).sc.is_null()
                || !self.valid_vspace((*caller).cap(TcbSlot::VSpace))
                || !self.highest_priority((*caller).priority)
                || (*caller).domain != self.sched.domain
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
            (*server).state = ThreadState::Receiving;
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
            SchedulingContext::handoff(sc, server, caller);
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

#[cfg(test)]
mod tests {
    mod config {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/board.rs"));
    }

    use config::TestBoard;

    use crate::kernel::{CapAddress, CapabilitySlot, KernelState, RawCap};
    extern crate std;

    use core::{array, ptr};
    use std::boxed::Box;

    use moa_uapi::{CapData, CapRights, FrameOp, MessageInfo, PhysAddr};

    use super::{CapabilityKind, Endpoint, IpcPath, Reply, Tcb, ThreadState};
    use crate::object::{
        AsidPool, AsidPoolEntry, FrameCap, Mapping, Refill, SchedulingContext, TcbSlot,
    };

    struct Fixture {
        client: Box<Tcb>,
        server: Box<Tcb>,
        endpoint: Box<Endpoint>,
        reply: Box<Reply>,
        sc: Box<SchedulingContext>,
        refills: Box<[Refill; 2]>,
        slots: Box<[CapabilitySlot; 16]>,
        root: Box<[u64; 512]>,
    }

    impl Fixture {
        fn new() -> Self {
            let mut refills = Box::new([Refill { ready: 0, amount: 100 }, Refill::EMPTY]);
            // SAFETY: 数组由 Box 保持地址稳定，fixture 在所有 SC 使用结束后才释放它。
            let mut sc = Box::new(unsafe { SchedulingContext::new(refills.as_mut_ptr(), 2) });
            sc.length = 1;
            let mut client = Box::new(Tcb::STOPPED);
            let mut server = Box::new(Tcb::STOPPED);
            let mut endpoint = Box::new(Endpoint::new());
            let mut reply = Box::new(Reply::new());
            let root = Box::new([0; 512]);
            let mut slots = Box::new(array::from_fn(|_| CapabilitySlot::new(RawCap::EMPTY)));
            // SAFETY: 每个能力都指向 fixture 保持存活、地址稳定且类型匹配的对象。
            unsafe {
                slots[1] = CapabilitySlot::new(CapAddress::new_cap_from_phys(
                    CapabilityKind::Endpoint,
                    PhysAddr::from(ptr::from_mut(&mut *endpoint) as u64),
                    42,
                    CapRights::ALL,
                ));
                slots[2] = CapabilitySlot::new(CapAddress::new_cap_from_phys(
                    CapabilityKind::Reply,
                    PhysAddr::from(ptr::from_mut(&mut *reply) as u64),
                    0,
                    CapRights::GRANT,
                ));
                let cspace = RawCap::new_cnode(
                    PhysAddr::from(slots.as_mut_ptr() as u64),
                    CapData::cnode(0, 60).value(),
                    CapRights::NONE,
                    4,
                );
                let vspace = CapAddress::new_cap_from_phys(
                    CapabilityKind::VSpace,
                    PhysAddr::from(root.as_ptr() as u64),
                    Mapping::new(1, 0).value(),
                    CapRights::NONE,
                );
                client.slots[TcbSlot::CSpace.value()].cap = cspace;
                server.slots[TcbSlot::CSpace.value()].cap = cspace;
                client.slots[TcbSlot::VSpace.value()].cap = vspace;
                server.slots[TcbSlot::VSpace.value()].cap = vspace;
            }
            client.priority = 100;
            server.priority = 100;
            client.state = ThreadState::Runnable;
            server.state = ThreadState::Receiving;
            client.sc = ptr::from_mut(&mut *sc);
            sc.owner = ptr::from_mut(&mut *client);
            server.reply = ptr::from_mut(&mut *reply);
            reply.thread = ptr::from_mut(&mut *server);
            server.wait_queue = Endpoint::wait_queue(ptr::from_mut(&mut *endpoint));
            endpoint.waiters.head = ptr::from_mut(&mut *server);
            endpoint.waiters.tail = ptr::from_mut(&mut *server);
            client.frame.user.x[2] = 11;
            client.frame.user.x[3] = 22;
            client.frame.user.x[4] = 33;
            client.frame.user.x[5] = 44;
            server.frame.user.x[2] = 101;
            server.frame.user.x[3] = 102;
            server.frame.user.x[4] = 103;
            server.frame.user.x[5] = 104;
            server.frame.user.x[6] = 106;
            server.frame.user.x[8] = 108;
            Self { client, server, endpoint, reply, sc, refills, slots, root }
        }
    }

    #[test]
    fn call_and_reply_transfer_sc_and_only_valid_mrs() {
        let mut f = Fixture::new();
        let mut pool = AsidPool { roots: [ptr::null_mut(); _] };
        pool.roots[1] = f.root.as_mut_ptr();
        let mut kernel = KernelState::test_storage();
        kernel.vm.asid_pools[0] = AsidPoolEntry { pool: ptr::from_mut(&mut pool), initialized: 2 };
        // SAFETY: fixture 提供完整有效的队列、能力和 SC，当前线程有足够预算。
        unsafe {
            let info = MessageInfo::new(9, 2);
            f.server.frame.user.x[..2].copy_from_slice(&[55, 66]);
            f.client.frame.user.x[..2].copy_from_slice(&[11, 22]);
            assert_eq!(
                kernel.fast_call::<TestBoard, 0>(&raw mut *f.client, 1, info.value()),
                IpcPath::Handoff {
                    next: &raw mut *f.server,
                    badge: 42,
                    info,
                    registers: &raw const *f.server
                }
            );
            assert_eq!(f.client.state, ThreadState::Calling);
            assert!(f.client.sc.is_null());
            assert_eq!(f.server.sc, ptr::from_mut(&mut *f.sc));
            assert_eq!(f.server.frame.user.x[..2], [55, 66]);
            assert_eq!(f.server.frame.user.x[2], 11);
            assert_eq!(f.server.frame.user.x[3], 22);
            assert_eq!(f.server.frame.user.x[4], 103);
            assert_eq!(f.server.frame.user.x[5], 104);
            assert_eq!(f.server.frame.user.x[6], 106);
            assert_eq!(f.server.frame.user.x[8], 108);
            assert!(f.endpoint.waiters.head.is_null());
            f.server.frame.user.x[2] = 77;
            let reply = MessageInfo::new(8, 1);
            assert_eq!(
                kernel.fast_reply_recv(&raw mut *f.server, 1, reply.value(), 2),
                Some((&raw mut *f.client, reply, &raw const *f.client))
            );
            assert_eq!(f.client.frame.user.x[..2], [11, 22]);
            assert_eq!(f.client.frame.user.x[2], 77);
            assert_eq!(f.client.frame.user.x[3], 22);
            assert_eq!(f.client.sc, ptr::from_mut(&mut *f.sc));
            assert!(f.server.sc.is_null());
            assert_eq!(f.server.state, ThreadState::Receiving);
            assert_eq!(f.endpoint.waiters.head, ptr::from_mut(&mut *f.server));
            assert_eq!(f.reply.thread, ptr::from_mut(&mut *f.server));
            assert!(f.sc.reply.is_null());
            assert_eq!(f.refills[0].amount, 100);
            assert_eq!(f.sc.consumed, 0);
        }
    }

    #[test]
    fn short_handoff_selects_valid_message_registers() {
        for length in 0..=4 {
            let mut f = Fixture::new();
            let original = f.client.frame;
            let receiver = f.server.frame;
            let mut pool = AsidPool { roots: [ptr::null_mut(); _] };
            pool.roots[1] = f.root.as_mut_ptr();
            let mut kernel = KernelState::test_storage();
            kernel.vm.asid_pools[0] =
                AsidPoolEntry { pool: ptr::from_mut(&mut pool), initialized: 2 };
            // SAFETY: fixture 保持完整有效的本核对象关系，源和目标为不同线程。
            let registers = unsafe {
                let request = MessageInfo::received(9, 7, 0, length);
                let IpcPath::Handoff { next, badge, info, registers } =
                    kernel.fast_call::<TestBoard, 0>(&raw mut *f.client, 1, request.value())
                else {
                    panic!();
                };
                assert_eq!(next, &raw mut *f.server);
                assert_eq!(badge, 42);
                assert_eq!(info, MessageInfo::new(9, length));
                if length == 4 {
                    assert_eq!(f.server.frame, receiver);
                }
                &(*registers).frame
            };
            let delivered = &registers.user.x[2..6];
            for index in 0..4 {
                let expected = if index < length { (index + 1) * 11 } else { index + 101 };
                assert_eq!(delivered[usize::try_from(index).unwrap()], expected);
            }
            assert_eq!(f.client.frame, original);
        }
    }

    #[test]
    fn frame_query_keeps_the_caller_and_checks_extra_caps_before_replying() {
        let mut f = Fixture::new();
        let mut kernel = KernelState::test_storage();
        let page = AsidPool { roots: [ptr::null_mut(); _] };
        let mut saved = f.client.frame;
        // SAFETY: 能力引用仍存活的对齐页，线程在测试中独占其寄存器现场。
        unsafe {
            let cap = FrameCap::new_frame(
                PhysAddr::from(ptr::from_ref(&page) as u64),
                Mapping::from(0),
                CapRights::NONE,
                12,
                false,
            )
            .into_raw();
            f.slots[1].cap = cap;
            let query = FrameOp::GetAddress.value();
            assert_eq!(
                kernel.fast_call::<TestBoard, 0>(
                    &raw mut *f.client,
                    1,
                    MessageInfo::with_caps(query, 1, 0).value()
                ),
                IpcPath::Invoke(&raw mut f.slots[1])
            );
            assert_eq!(f.client.frame, saved);
            assert_eq!(
                kernel.fast_call::<TestBoard, 0>(
                    &raw mut *f.client,
                    1,
                    MessageInfo::new(query, 0).value()
                ),
                IpcPath::Resume
            );
            saved.user.x[0] = 0;
            saved.user.x[1] = MessageInfo::new(0, 1).value();
            saved.user.x[2] = CapAddress::value(&cap);
        }
        assert_eq!(f.client.frame, saved);
    }

    #[test]
    fn failed_call_checks_do_not_commit_any_state() {
        for condition in 0..7 {
            let mut f = Fixture::new();
            let mut pool = AsidPool { roots: [ptr::null_mut(); _] };
            pool.roots[1] = f.root.as_mut_ptr();
            if condition == 0 {
                pool.roots[1] = ptr::null_mut();
            }
            if condition == 1 {
                // SAFETY: 保留有效对象地址，只移除 Endpoint 的 Write 权限。
                f.slots[1].cap = unsafe {
                    CapAddress::new_cap_from_phys(
                        CapabilityKind::Endpoint,
                        PhysAddr::from(ptr::from_mut(&mut *f.endpoint) as u64),
                        42,
                        CapRights::READ,
                    )
                };
            }
            if condition == 2 {
                f.server.sc = ptr::from_mut(&mut *f.sc);
            }
            if condition == 3 {
                f.server.reply = ptr::null_mut();
            }
            if condition == 4 {
                f.server.domain = 1;
            }
            if condition == 5 {
                f.client.fault = 1;
            }
            let before = f.server.frame;
            let mut kernel = KernelState::test_storage();
            kernel.vm.asid_pools[0] =
                AsidPoolEntry { pool: ptr::from_mut(&mut pool), initialized: 2 };
            let info = MessageInfo::with_caps(7, u64::from(condition == 6), 4).value();
            // SAFETY: fixture 的存储和链接有效，只改变快速路径明确检查的条件。
            unsafe {
                let fallback = if condition == 5 {
                    IpcPath::Slow
                } else {
                    IpcPath::Invoke(&raw mut f.slots[1])
                };
                assert_eq!(kernel.fast_call::<TestBoard, 0>(&raw mut *f.client, 1, info), fallback);
            }
            assert_eq!(f.client.state, ThreadState::Runnable);
            assert_eq!(f.server.state, ThreadState::Receiving);
            assert_eq!(f.server.frame, before);
            assert_eq!(f.endpoint.waiters.head, ptr::from_mut(&mut *f.server));
            assert_eq!(f.reply.thread, ptr::from_mut(&mut *f.server));
            assert!(f.sc.reply.is_null());
            assert_eq!(f.slots[1].cap.data(), 42);
        }
    }

    #[test]
    fn reply_outside_chain_head_falls_back_without_returning_budget() {
        let mut f = Fixture::new();
        let mut pool = AsidPool { roots: [ptr::null_mut(); _] };
        pool.roots[1] = f.root.as_mut_ptr();
        let mut kernel = KernelState::test_storage();
        kernel.vm.asid_pools[0] = AsidPoolEntry { pool: ptr::from_mut(&mut pool), initialized: 2 };
        // SAFETY: fixture 保持所有对象有效；测试只改变链顶标识，不制造悬空指针。
        unsafe {
            let info = MessageInfo::new(0, 0);
            assert_eq!(
                kernel.fast_call::<TestBoard, 0>(&raw mut *f.client, 1, info.value()),
                IpcPath::Handoff {
                    next: &raw mut *f.server,
                    badge: 42,
                    info,
                    registers: &raw const *f.server
                }
            );
            f.sc.reply = ptr::null_mut();
            assert_eq!(kernel.fast_reply_recv(&raw mut *f.server, 1, info.value(), 2), None);
        }
        assert_eq!(f.server.sc, ptr::from_mut(&mut *f.sc));
        assert!(f.client.sc.is_null());
        assert_eq!(f.client.state, ThreadState::Calling);
        assert!(f.endpoint.waiters.head.is_null());
    }
}
