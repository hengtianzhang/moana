// SPDX-License-Identifier: Apache-2.0
//! IPC 等待队列、通知与 MCS 回复链。

use core::ptr;
use core::sync::atomic::{AtomicU64, Ordering};

use moa_uapi::{CapRights, ErrorCode, IpcBuffer, MessageInfo};

use super::capability::can_reply;
use super::queue::WaitQueue;
use super::{
    Capability, CapabilityKind, Endpoint, InvocationError, KernelEntry, Notification, Reply,
    SchedulingContext, Tcb, TcbSlot, ThreadState,
};
use crate::arch;
use crate::config::KernelConfig;

/// 通过接收者或发送者的 Frame 能力访问单个对齐字。共享页可同时被其他核访问。
#[inline(always)]
pub(super) unsafe fn load_word(word: *mut u64) -> u64 {
    // SAFETY: 调用方已验证完整 IPC buffer 的对齐、范围和读权限。
    unsafe { AtomicU64::from_ptr(word).load(Ordering::Relaxed) }
}

#[inline(always)]
pub(super) unsafe fn store_word(word: *mut u64, value: u64) {
    // SAFETY: 调用方已验证完整 IPC buffer 的对齐、范围和写权限。
    unsafe { AtomicU64::from_ptr(word).store(value, Ordering::Relaxed) }
}

/// 在已校验的同一字范围内，将现场写入共享 IPC buffer。
pub(super) unsafe fn store_registers(
    buffer: *mut IpcBuffer,
    context: *const u64,
    start: usize,
    count: usize,
) {
    // SAFETY: 调用方验证两端范围和写权限，现场由内核保活，共享槽按字原子写入。
    unsafe {
        let slots = (&raw mut (*buffer).msg).cast::<u64>();
        for i in start..start + count {
            store_word(slots.add(i), context.add(i).read());
        }
    }
}

/// 在已校验的同一字范围内，从共享 IPC buffer 读入现场。
pub(super) unsafe fn load_registers(
    buffer: *mut IpcBuffer,
    context: *mut u64,
    start: usize,
    count: usize,
) {
    // SAFETY: 调用方验证两端范围和读权限，现场由本核独占，共享槽按字原子读取。
    unsafe {
        let slots = (&raw mut (*buffer).msg).cast::<u64>();
        for i in start..start + count {
            context.add(i).write(load_word(slots.add(i)));
        }
    }
}

impl Tcb {
    pub(crate) unsafe fn message_word(&self, index: usize) -> u64 {
        // SAFETY: 调用方保证有效线程；index 在消息头限制的有效前缀内。
        unsafe {
            let registers = &self.frame.user;
            match index {
                0 => registers.x[2],
                1 => registers.x[3],
                2 => registers.x[4],
                3 => registers.x[5],
                _ => {
                    let buffer = self.ipc_buffer(false);
                    load_word(&raw mut (*buffer).msg[index])
                },
            }
        }
    }

    pub(crate) unsafe fn write_message_word(&mut self, index: usize, word: u64) {
        // SAFETY: 调用方保证有效线程；内存部分只在有效且可写的 IPC buffer 上调用。
        unsafe {
            match index {
                0 => self.frame.user.x[2] = word,
                1 => self.frame.user.x[3] = word,
                2 => self.frame.user.x[4] = word,
                3 => self.frame.user.x[5] = word,
                _ => {
                    let buffer = self.ipc_buffer(true);
                    store_word(&raw mut (*buffer).msg[index], word);
                },
            }
        }
    }

    pub(crate) const fn ipc_buffer(&self, write: bool) -> *mut IpcBuffer {
        let cap = self.cap(TcbSlot::IpcBuffer);
        let rights = cap.rights();
        if !matches!(cap.kind(), CapabilityKind::Frame)
            || cap.device()
            || !rights.contains(CapRights::READ)
            || (write && !rights.contains(CapRights::WRITE))
        {
            return ptr::null_mut();
        }
        self.buffer_ptr
    }

    /// 非空寄存器传输要求调用线程已绑定具备相应权限的缓冲区。
    pub(super) const fn register_buffer(
        &self,
        write: bool,
    ) -> Result<*mut IpcBuffer, InvocationError> {
        let buffer = self.ipc_buffer(write);
        if buffer.is_null() {
            Err(InvocationError::new(ErrorCode::TruncatedMessage))
        } else {
            Ok(buffer)
        }
    }

    pub(crate) fn message_length(&self) -> usize {
        let length = arch::word_to_usize(MessageInfo::from(self.frame.user.x[1]).nr_mrs());
        if length <= 4 {
            return length;
        }
        let max = if self.ipc_buffer(false).is_null() {
            4
        } else {
            arch::word_to_usize(MessageInfo::MAX_MRS)
        };
        length.min(max)
    }
}

impl<C: KernelConfig, const RAM_BASE: u64> KernelEntry<'_, C, RAM_BASE> {
    /// 投递附带能力时可能更新发送能力所在槽的派生链，进入队列操作前保存能力。
    pub(crate) unsafe fn send_ipc(
        &mut self,
        sender: *mut Tcb,
        cap: Capability,
        blocking: bool,
        call: bool,
        donate: bool,
    ) {
        // SAFETY: 调用方已验证 Endpoint 能力及写权限，队列和线程由本核独占。
        unsafe {
            let endpoint = cap.pointer::<Endpoint>();
            if !(*endpoint).sending && !(*endpoint).waiters.head.is_null() {
                let receiver = (*endpoint).waiters.head;
                let reply = (*receiver).reply;
                Self::remove_waiter(receiver);
                Self::deliver(sender, receiver, endpoint, cap.data(), cap.rights());
                self.establish_call(sender, receiver, reply, call, donate, cap.rights());
                (*receiver).state = ThreadState::Runnable;
                self.enqueue_ready(receiver);
            } else if blocking {
                (*sender).send_badge = cap.data();
                (*sender).send_rights = cap.rights().value();
                (*sender).send_call = call;
                (*sender).send_donate = donate;
                (*sender).state = ThreadState::Sending;
                self.append_waiter(Endpoint::wait_queue(endpoint), sender);
            }
        }
    }

    pub(crate) unsafe fn receive_ipc(
        &mut self,
        receiver: *mut Tcb,
        endpoint: *mut Endpoint,
        blocking: bool,
        reply: *mut Reply,
    ) {
        // SAFETY: 调用方已验证端点、Read 权限和可选 Reply，所有对象均由本核独占。
        unsafe {
            if !reply.is_null() && !(*reply).thread.is_null() {
                self.cancel_reply(reply, true);
            }
            let notification = (*receiver).notification;
            if !notification.is_null() && (*notification).pending {
                self.take_signal(receiver, notification);
                return;
            }
            if blocking {
                self.return_notification_sc(receiver);
            }
            if (*endpoint).sending && !(*endpoint).waiters.head.is_null() {
                let sender = (*endpoint).waiters.head;
                let rights = CapRights::from((*sender).send_rights);
                Self::remove_waiter(sender);
                Self::deliver(sender, receiver, endpoint, (*sender).send_badge, rights);
                self.establish_call(
                    sender,
                    receiver,
                    reply,
                    (*sender).send_call,
                    (*sender).send_donate,
                    rights,
                );
                self.enqueue_ready(sender);
            } else if blocking {
                (*receiver).state = ThreadState::Receiving;
                (*receiver).reply = reply;
                if !reply.is_null() {
                    (*reply).thread = receiver;
                }
                (*endpoint).sending = false;
                self.append_waiter(Endpoint::wait_queue(endpoint), receiver);
            } else {
                (*receiver).frame.user.x[0] = 0;
            }
        }
    }

    pub(crate) unsafe fn establish_call(
        &mut self,
        sender: *mut Tcb,
        receiver: *mut Tcb,
        reply: *mut Reply,
        call: bool,
        donate: bool,
        rights: CapRights,
    ) {
        // SAFETY: 双方线程和可选 Reply 均有效，发送方已离开等待队列。
        unsafe {
            if !reply.is_null() {
                (*reply).thread = ptr::null_mut();
                (*receiver).reply = ptr::null_mut();
            }
            if call || (*sender).fault != 0 {
                if reply.is_null() || !can_reply(rights) {
                    (*sender).state = ThreadState::Inactive;
                    return;
                }
                (*sender).state = ThreadState::Calling;
                (*sender).reply = reply;
                (*reply).thread = sender;
            } else {
                (*sender).state = ThreadState::Runnable;
            }
            let sc = (*sender).sc;
            if donate && !sc.is_null() && (*receiver).sc.is_null() {
                self.remove_release(sender);
                self.dequeue_ready(sender);
                if call || (*sender).fault != 0 {
                    Reply::push(reply, sc);
                }
                SchedulingContext::handoff(sc, sender, receiver);
            }
        }
    }

    pub(crate) unsafe fn send_reply(
        &mut self,
        sender: *mut Tcb,
        reply: *mut Reply,
        rights: CapRights,
    ) {
        // SAFETY: cap 已被检查为有效 Reply 能力，其调用链由本核独占维护。
        unsafe {
            let receiver = (*reply).thread;
            if receiver.is_null() || (*receiver).state != ThreadState::Calling {
                return;
            }
            if (*receiver).fault == 0 {
                Self::deliver(sender, receiver, ptr::null_mut(), 0, rights);
            } else {
                Self::reply_fault(sender, receiver);
            }
            self.cancel_reply(reply, true);
            if (*receiver).fault == 0 {
                (*receiver).state = ThreadState::Runnable;
                self.enqueue_ready(receiver);
            }
        }
    }

    pub(crate) unsafe fn cancel_reply(&mut self, reply: *mut Reply, return_sc: bool) {
        // SAFETY: Reply、关联线程及双向 SC 链链接均为内核维护的有效对象。
        unsafe {
            let thread = (*reply).thread;
            if thread.is_null() {
                return;
            }
            if (*thread).state == ThreadState::Receiving {
                Self::remove_waiter(thread);
            }
            let sc = (*reply).sc;
            let previous = (*reply).previous;
            let next = (*reply).next;
            if !sc.is_null() && (*sc).reply == reply {
                Reply::pop(reply, sc, return_sc);
                if return_sc && (*thread).sc.is_null() {
                    let owner = (*sc).owner;
                    if !owner.is_null() {
                        self.remove_release(owner);
                        self.dequeue_ready(owner);
                    }
                    SchedulingContext::handoff(sc, owner, thread);
                }
            } else if !previous.is_null() {
                (*previous).next = ptr::null_mut();
            }
            if !next.is_null() {
                (*next).previous = ptr::null_mut();
            }
            *reply = Reply::new();
            (*thread).reply = ptr::null_mut();
            (*thread).state = ThreadState::Inactive;
        }
    }

    pub(crate) unsafe fn send_signal(&mut self, notification: *mut Notification, badge: u64) {
        // SAFETY: notification 及其线程链接有效，调用方已经验证发送能力。
        unsafe {
            if (*notification).pending {
                (*notification).badge |= badge;
                return;
            }
            let mut receiver = (*notification).waiters.head;
            if receiver.is_null() {
                let bound = (*notification).bound;
                if !bound.is_null() && (*bound).state == ThreadState::Receiving {
                    receiver = bound;
                }
            }
            if receiver.is_null() {
                (*notification).badge = badge;
                (*notification).pending = true;
                return;
            }
            let reply = (*receiver).reply;
            Self::remove_waiter(receiver);
            if !reply.is_null() {
                (*reply).thread = ptr::null_mut();
                (*receiver).reply = ptr::null_mut();
            }
            (*receiver).frame.user.x[0] = badge;
            (*receiver).state = ThreadState::Runnable;
            self.donate_notification_sc(receiver, notification);
            self.enqueue_ready(receiver);
        }
    }

    pub(crate) unsafe fn receive_signal(
        &mut self,
        receiver: *mut Tcb,
        notification: *mut Notification,
        blocking: bool,
    ) {
        // SAFETY: 接收能力和绑定归属已验证，通知及其队列由本核独占。
        unsafe {
            if (*notification).pending {
                self.take_signal(receiver, notification);
            } else if blocking {
                self.return_notification_sc(receiver);
                (*receiver).state = ThreadState::Waiting;
                self.append_waiter(&raw mut (*notification).waiters, receiver);
            } else {
                (*receiver).frame.user.x[0] = 0;
            }
        }
    }

    pub(super) unsafe fn take_signal(
        &mut self,
        receiver: *mut Tcb,
        notification: *mut Notification,
    ) {
        // SAFETY: 调用方保证通知已有信号，接收者和通知均有效。
        unsafe {
            (*receiver).frame.user.x[0] = (*notification).badge;
            (*notification).badge = 0;
            (*notification).pending = false;
            self.donate_notification_sc(receiver, notification);
        }
    }

    unsafe fn donate_notification_sc(
        &mut self,
        receiver: *mut Tcb,
        notification: *mut Notification,
    ) {
        // SAFETY: 通知与其可选 SC 绑定有效，线程链接由本核独占。
        unsafe {
            let sc = (*notification).sc;
            if (*receiver).sc.is_null()
                && !sc.is_null()
                && (*sc).owner.is_null()
                && (*sc).ready(self.sched.now)
            {
                (*sc).owner = receiver;
                (*receiver).sc = sc;
            }
        }
    }

    unsafe fn return_notification_sc(&mut self, thread: *mut Tcb) {
        // SAFETY: 线程及其 SC 由本核独占，不访问不存在的绑定。
        unsafe {
            let sc = (*thread).sc;
            if !sc.is_null() && !(*sc).notification.is_null() && (*(*sc).notification).sc == sc {
                self.remove_release(thread);
                self.dequeue_ready(thread);
                (*sc).owner = ptr::null_mut();
                (*thread).sc = ptr::null_mut();
            }
        }
    }

    pub(crate) unsafe fn append_waiter(&mut self, queue: *mut WaitQueue, thread: *mut Tcb) {
        // SAFETY: 线程尚未排队，queue 和所有既有节点均为有效的本核对象。
        unsafe {
            self.dequeue_ready(thread);
            let sending = (*thread).state == ThreadState::Sending;
            let badge = (*thread).send_badge;
            let priority = (*thread).priority;
            let mut before_badge = ptr::null_mut();
            let mut previous = (*queue).tail;
            let mut next = ptr::null_mut();
            if !previous.is_null() && (*previous).priority < priority {
                let head = (*queue).head;
                if (*head).priority < priority {
                    previous = ptr::null_mut();
                    next = head;
                } else {
                    while (*previous).priority < priority {
                        if sending && (*previous).send_badge == badge {
                            before_badge = previous;
                        }
                        next = previous;
                        previous = (*previous).wait_links.previous;
                    }
                }
            }
            (*queue).insert_between(previous, next, thread, thread);
            (*thread).wait_queue = queue;
            if sending {
                // SAFETY: 只有 Endpoint 收容发送者，入队指针保留完整端点的来源。
                let endpoint = queue.cast::<Endpoint>();
                (*endpoint).sending = true;
                if badge != 0 {
                    (*endpoint).index_sender(thread, before_badge);
                }
            }
        }
    }

    pub(crate) unsafe fn remove_waiter(thread: *mut Tcb) {
        // SAFETY: 可选等待队列及双向链接由本核维护，thread 始终有效。
        unsafe {
            let queue = (*thread).wait_queue;
            if queue.is_null() {
                return;
            }
            Self::unlink_waiter(queue, thread);
            if (*thread).state == ThreadState::Sending {
                // SAFETY: 发送线程的队列指针来自 Endpoint::wait_queue。
                let endpoint = queue.cast::<Endpoint>();
                if (*thread).send_badge != 0 {
                    (*endpoint).unindex_sender(thread);
                }
                if (*queue).head.is_null() {
                    (*endpoint).sending = false;
                }
            }
        }
    }

    pub(super) unsafe fn unlink_waiter(queue: *mut WaitQueue, thread: *mut Tcb) {
        // SAFETY: thread 在此双向等待队列中。本核独占所有链接。
        unsafe {
            (*queue).unlink(thread, (*thread).wait_links.previous);
            (*thread).wait_queue = ptr::null_mut();
        }
    }
}

#[cfg(test)]
mod tests {
    use core::{array, ptr};

    use moa_uapi::CapRights;

    use super::{Endpoint, Notification, Reply, Tcb, ThreadState};
    use crate::config::KernelConfig;
    use crate::kernel::KernelState;
    use crate::syscall::{KernelEntry, Refill, SchedulingContext};

    #[test]
    fn waiters_keep_fifo_within_each_priority() {
        fn check<C: KernelConfig>(mut kernel: KernelEntry<'_, C, 0>) {
            for state in [ThreadState::Receiving, ThreadState::Sending] {
                let mut endpoint = Endpoint::new();
                let mut threads: [Tcb; 7] = array::from_fn(|_| Tcb::STOPPED);
                let entries = [(100, 2), (40, 1), (130, 1), (130, 1), (115, 2), (10, 1), (130, 2)];
                // SAFETY: 端点和线程均由本测试独占，队列清空前地址稳定。
                unsafe {
                    for (thread, (priority, badge)) in threads.iter_mut().zip(entries) {
                        thread.state = state;
                        thread.priority = priority;
                        thread.send_badge = badge;
                        kernel.append_waiter(Endpoint::wait_queue(&raw mut endpoint), thread);
                    }
                    assert_eq!(endpoint.waiters.tail, &raw mut threads[5]);
                    for i in [2, 3, 6, 4, 0, 1, 5] {
                        assert_eq!(endpoint.waiters.head, &raw mut threads[i]);
                        assert!(threads[i].wait_links.previous.is_null());
                        KernelEntry::<C, 0>::remove_waiter(endpoint.waiters.head);
                    }
                    assert!(endpoint.waiters.head.is_null());
                    assert!(endpoint.waiters.tail.is_null());
                    assert!(endpoint.badges.is_null());
                }
            }
        }

        let mut global = KernelState::test_storage();
        check(KernelState::test_entry(&mut global));
    }

    #[test]
    fn notification_reorders_cancels_and_delivers_to_waiters() {
        let mut global = KernelState::test_storage();
        let mut kernel = KernelState::test_entry(&mut global);
        let mut notification = Notification::new();
        let mut threads: [Tcb; 3] = array::from_fn(|_| Tcb::STOPPED);
        // SAFETY: 本测试独占通知和等待线程，直至最后一个等待者出队。
        unsafe {
            for thread in &mut threads {
                kernel.receive_signal(thread, &raw mut notification, true);
            }
            kernel.set_priority(&raw mut threads[2], 10);
            assert_eq!(notification.waiters.head, &raw mut threads[2]);
            kernel.cancel_ipc(&raw mut threads[0]);
            assert!(threads[0].wait_queue.is_null());
            kernel.send_signal(&raw mut notification, 42);
            assert_eq!(threads[2].frame.user.x[0], 42);
            assert_eq!(threads[2].state, ThreadState::Runnable);
            assert_eq!(notification.waiters.head, &raw mut threads[1]);
            kernel.cancel_ipc(&raw mut threads[1]);
            assert!(notification.waiters.head.is_null());
            assert!(notification.waiters.tail.is_null());
            kernel.send_signal(&raw mut notification, 7);
            assert!(notification.pending);
            assert_eq!(notification.badge, 7);
        }
    }

    #[test]
    fn nested_reply_returns_sc_in_order_and_cancellation_breaks_older_chain() {
        let mut first = Tcb::STOPPED;
        let mut middle = Tcb::STOPPED;
        let mut last = Tcb::STOPPED;
        let mut outer = Reply::new();
        let mut inner = Reply::new();
        let mut refills = [Refill::EMPTY; 2];
        let mut global = KernelState::test_storage();
        let mut kernel = KernelState::test_entry(&mut global);
        // SAFETY: 所有线程、Reply、SC 和数组在整个测试期间独占且地址稳定。
        unsafe {
            let mut sc = SchedulingContext::new(refills.as_mut_ptr(), 2);
            let sc_ptr = ptr::from_mut(&mut sc);
            let first_ptr = ptr::from_mut(&mut first);
            let middle_ptr = ptr::from_mut(&mut middle);
            let last_ptr = ptr::from_mut(&mut last);
            first.sc = sc_ptr;
            sc.owner = first_ptr;
            kernel.establish_call(
                first_ptr,
                middle_ptr,
                ptr::from_mut(&mut outer),
                true,
                true,
                CapRights::ALL,
            );
            kernel.establish_call(
                middle_ptr,
                last_ptr,
                ptr::from_mut(&mut inner),
                true,
                true,
                CapRights::ALL,
            );
            assert_eq!(last.sc, sc_ptr);
            assert!(outer.sc.is_null());
            assert_eq!(inner.sc, sc_ptr);
            kernel.cancel_reply(ptr::from_mut(&mut inner), true);
            assert!(last.sc.is_null());
            assert_eq!(middle.sc, sc_ptr);
            assert_eq!(outer.sc, sc_ptr);
            assert_eq!(sc.reply, ptr::from_mut(&mut outer));
            kernel.cancel_reply(ptr::from_mut(&mut outer), true);
            assert_eq!(first.sc, sc_ptr);
            assert!(middle.sc.is_null());
            assert!(sc.reply.is_null());
            assert_eq!(first.state, ThreadState::Inactive);

            kernel.establish_call(
                first_ptr,
                middle_ptr,
                ptr::from_mut(&mut outer),
                true,
                true,
                CapRights::ALL,
            );
            kernel.establish_call(
                middle_ptr,
                last_ptr,
                ptr::from_mut(&mut inner),
                true,
                true,
                CapRights::ALL,
            );
            kernel.cancel_reply(ptr::from_mut(&mut outer), false);
            assert!(inner.previous.is_null());
            assert_eq!(inner.sc, sc_ptr);
            kernel.cancel_reply(ptr::from_mut(&mut inner), true);
            assert_eq!(middle.sc, sc_ptr);
            assert!(first.sc.is_null());
            assert!(sc.reply.is_null());
        }
    }
}
