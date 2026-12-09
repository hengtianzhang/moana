// SPDX-License-Identifier: Apache-2.0
//! 非零 badge 的等待发送者索引，只占用端点和已阻塞 TCB 的存储。

use core::ptr;

use super::{Tcb, ThreadState};
use crate::config::KernelConfig;
use crate::kernel::{Badge, Cap, CapabilityKind, KernelState, Ring, WaitQueue};
use crate::syscall::Result;

/// 同步会合点，一条按优先级排列的双向等待队列。
#[repr(C)]
#[derive(Debug)]
pub(crate) struct Endpoint {
    pub(crate) waiters: WaitQueue,
    /// 有发送者排队时为 true，空队列时为 false。
    pub(crate) sending: bool,
    pub(super) badges: *mut Tcb,
}

impl Endpoint {
    /// 发送线程从队列指针找回 badge 索引，保留完整端点指针的来源。
    #[inline(always)]
    pub(crate) const fn wait_queue(endpoint: *mut Self) -> *mut WaitQueue {
        const { assert!(core::mem::offset_of!(Endpoint, waiters) == 0) };
        endpoint.cast()
    }

    /// 构造空端点。
    pub(crate) const fn new() -> Self {
        Self { waiters: WaitQueue::EMPTY, sending: false, badges: ptr::null_mut() }
    }

    /// 发送者进入等待队列后，更新端点的发送状态和 badge 索引。
    #[inline(always)]
    pub(crate) unsafe fn sender_enqueued(
        queue: *mut WaitQueue,
        thread: *mut Tcb,
        badge: u64,
        before: *mut Tcb,
    ) {
        // SAFETY: queue 来自 Endpoint::wait_queue，thread 已进入队列。
        // before 是排在 thread 之后的首个同 badge 发送者，或为空。
        unsafe {
            let endpoint = queue.cast::<Self>();
            (*endpoint).sending = true;
            if badge != 0 {
                (*endpoint).index_sender(thread, badge, before);
            }
        }
    }

    /// 发送者离开等待队列后，移除索引并在队列为空时清除发送状态。
    #[inline(always)]
    pub(crate) unsafe fn sender_dequeued(queue: *mut WaitQueue, thread: *mut Tcb) {
        // SAFETY: queue 来自 Endpoint::wait_queue，thread 已从主队列摘下。
        unsafe {
            let endpoint = queue.cast::<Self>();
            let badge = (*thread).pending_send.badge;
            if badge != 0 {
                (*endpoint).unindex_sender(thread, badge);
            }
            if (*queue).head.is_null() {
                (*endpoint).sending = false;
            }
        }
    }

    /// 每层消耗 badge 的一位，最多走 64 条边。返回命中节点或插入位置。
    unsafe fn badge_slot(&mut self, badge: u64) -> *mut *mut Tcb {
        let mut slot = &raw mut self.badges;
        let mut bits = badge;
        // SAFETY: 树中每个代表均为此端点的存活发送者。
        unsafe {
            while !(*slot).is_null() && (**slot).pending_send.badge != badge {
                slot = &raw mut (**slot).badge_children[(bits & 1) as usize];
                bits >>= 1;
            }
        }
        slot
    }

    unsafe fn index_sender(&mut self, thread: *mut Tcb, badge: u64, before: *mut Tcb) {
        // SAFETY: 主队列中间插入时，before 指向其后首个同 badge 发送者或为空。
        unsafe {
            let slot = self.badge_slot(badge);
            let head = *slot;
            if head.is_null() {
                (*thread).badge_children = [ptr::null_mut(); 2];
                (*thread).pending_send.badge_leader = true;
                Badge::singleton(thread);
                *slot = thread;
                return;
            }
            let next = if before.is_null() { head } else { before };
            Badge::insert_before(next, thread);
            // 插到端点队首时，thread 也位于同 badge 的所有发送者之前。
            if before == head || (*thread).wait_links.previous.is_null() {
                Self::replace_badge_leader(slot, head, thread);
            }
        }
    }

    unsafe fn unindex_sender(&mut self, thread: *mut Tcb, badge: u64) {
        // SAFETY: thread 正在此端点等待，树和同 badge 的环均由本核独占。
        unsafe {
            let next = Badge::remove(thread);
            if !(*thread).pending_send.badge_leader {
                return;
            }
            let slot = self.badge_slot(badge);
            if next == thread {
                Self::remove_badge(slot, thread);
            } else {
                Self::replace_badge_leader(slot, thread, next);
            }
        }
    }

    #[inline(always)]
    unsafe fn replace_badge_leader(slot: *mut *mut Tcb, previous: *mut Tcb, next: *mut Tcb) {
        // SAFETY: slot 指向 previous，next 是同 badge 的新环首。
        unsafe {
            (*previous).pending_send.badge_leader = false;
            (*next).pending_send.badge_leader = true;
            (*next).badge_children = (*previous).badge_children;
            *slot = next;
        }
    }

    unsafe fn remove_badge(slot: *mut *mut Tcb, head: *mut Tcb) {
        // SAFETY: slot 指向 head。从该子树摘叶节点替代组首，公共位前缀仍然有效。
        unsafe {
            (*head).pending_send.badge_leader = false;
            let mut leaf = slot;
            loop {
                let children = &raw mut (**leaf).badge_children;
                let branch = usize::from((*children)[0].is_null());
                let child = &raw mut (*children)[branch];
                if (*child).is_null() {
                    break;
                }
                leaf = child;
            }
            let replacement = *leaf;
            *leaf = ptr::null_mut();
            if replacement != head {
                (*replacement).badge_children = (*head).badge_children;
                *slot = replacement;
            }
        }
    }
}

// Retype 以清零的存储建立空端点。
const _: () = {
    let endpoint = Endpoint::new();
    assert!(endpoint.waiters.head.is_null() && endpoint.waiters.tail.is_null());
    assert!(!endpoint.sending && endpoint.badges.is_null());
};

pub(crate) type EndpointCap = Cap<{ CapabilityKind::Endpoint }>;

impl EndpointCap {
    #[inline(always)]
    pub(crate) const fn endpoint(&self) -> *mut Endpoint {
        self.as_raw().pointer()
    }

    #[inline(always)]
    pub(crate) const fn badge(&self) -> u64 {
        self.as_raw().data()
    }
}

impl KernelState {
    /// 销毁端点时一次丢弃发送索引，再取消整条等待队列。
    pub(crate) unsafe fn finalise_endpoint(&mut self, endpoint: *mut Endpoint) {
        // SAFETY: 最后一份能力仍保活端点，取消期间没有新的发送者访问索引。
        unsafe {
            (*endpoint).sending = false;
            (*endpoint).badges = ptr::null_mut();
            self.cancel_waiters(Endpoint::wait_queue(endpoint));
        }
    }

    pub(super) unsafe fn cancel_badged_sends<C: KernelConfig>(
        &mut self,
        current: *mut Tcb,
        endpoint: *mut Endpoint,
        badge: u64,
    ) -> Result<()> {
        if badge == 0 {
            return Ok(());
        }
        // SAFETY: 端点能力及本批线程均保活，提交同 badge 的剩余环首后才能让出内核。
        unsafe {
            let slot = (*endpoint).badge_slot(badge);
            let mut first = *slot;
            if first.is_null() {
                return Ok(());
            }
            let tail = (*first).badge_links.previous;
            loop {
                let mut thread = first;
                for _ in 0..8 {
                    let next = (*thread).badge_links.next;
                    Self::unlink_waiter(Endpoint::wait_queue(endpoint), thread);
                    if (*thread).fault.is_pending() {
                        (*thread).state = ThreadState::Inactive;
                    } else {
                        self.make_ready(thread);
                    }
                    if thread == tail {
                        Endpoint::remove_badge(slot, first);
                        (*endpoint).sending = !(*endpoint).waiters.head.is_null();
                        return Ok(());
                    }
                    thread = next;
                }
                (*tail).badge_links.next = thread;
                (*thread).badge_links.previous = tail;
                Endpoint::replace_badge_leader(slot, first, thread);
                self.check_preemption::<C>(current)?;
                first = thread;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    mod config {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/board.rs"));
    }

    use core::{array, ptr};

    use config::TestBoard;
    use moa_uapi::LookupError;

    use super::{Endpoint, Tcb, ThreadState};
    use crate::kernel::{FaultState, KernelState};

    #[test]
    fn waiters_keep_fifo_within_each_priority() {
        let mut kernel = KernelState::test_storage();
        for state in [ThreadState::WaitRecv, ThreadState::WaitSend] {
            let mut endpoint = Endpoint::new();
            let mut threads: [Tcb; 7] = array::from_fn(|_| Tcb::new());
            let entries = [(100, 2), (40, 1), (130, 1), (130, 1), (115, 2), (10, 1), (130, 2)];
            // SAFETY: 端点和线程均由本测试独占，队列清空前地址稳定。
            unsafe {
                for (thread, (priority, badge)) in threads.iter_mut().zip(entries) {
                    thread.state = state;
                    thread.priority = priority;
                    thread.pending_send.badge = badge;
                    kernel.append_waiter(Endpoint::wait_queue(&raw mut endpoint), thread);
                }
                assert_eq!(endpoint.waiters.tail, &raw mut threads[5]);
                for i in [2, 3, 6, 4, 0, 1, 5] {
                    assert_eq!(endpoint.waiters.head, &raw mut threads[i]);
                    assert!(threads[i].wait_links.previous.is_null());
                    KernelState::remove_waiter(endpoint.waiters.head);
                }
                assert!(endpoint.waiters.head.is_null());
                assert!(endpoint.waiters.tail.is_null());
                assert!(endpoint.badges.is_null());
            }
        }
    }

    #[test]
    fn cancellation_resumes_after_queue_changes_in_priority_order() {
        let mut kernel = KernelState::test_storage();
        let mut endpoint = Endpoint::new();
        let mut threads: [Tcb; 32] = array::from_fn(|_| Tcb::new());
        // SAFETY: 两条队列及所有线程在本测试内地址稳定，线程没有可捐出的 SC。
        unsafe {
            for (i, thread) in threads.iter_mut().enumerate() {
                thread.pending_send.badge = if i % 2 == 0 { 1 } else { 1 << (i / 2) | 2 };
                thread.priority = u8::try_from(i).unwrap();
                thread.state = ThreadState::WaitSend;
                kernel.append_waiter(Endpoint::wait_queue(&raw mut endpoint), thread);
            }
            kernel
                .cancel_badged_sends::<TestBoard>(ptr::null_mut(), &raw mut endpoint, u64::MAX)
                .unwrap();
            kernel.sched.reschedule = true;
            assert!(
                kernel
                    .cancel_badged_sends::<TestBoard>(ptr::null_mut(), &raw mut endpoint, 1)
                    .is_err()
            );
            for (i, thread) in threads.iter().enumerate() {
                assert_eq!(thread.state == ThreadState::Runnable, i % 2 == 0 && i >= 16);
            }
            assert!(threads[14].pending_send.badge_leader);
            assert!(!threads[16].pending_send.badge_leader);
            kernel.suspend_thread(&raw mut threads[14]);
            assert!(threads[12].pending_send.badge_leader);
            assert!(!threads[0].pending_send.badge_leader);
            kernel.set_priority(ptr::null_mut(), &raw mut threads[0], 100);
            assert!(threads[0].pending_send.badge_leader);
            assert!(!threads[12].pending_send.badge_leader);
            threads[2].fault = FaultState::capability(0, 0, false, LookupError::InvalidRoot);
            kernel.cancel_badged_sends::<TestBoard>(ptr::null_mut(), &raw mut endpoint, 1).unwrap();
            assert_eq!(threads[2].state, ThreadState::Inactive);
            assert_eq!(threads[14].state, ThreadState::Inactive);
            for i in (1..32).step_by(2) {
                let badge = threads[i].pending_send.badge;
                assert_eq!(*endpoint.badge_slot(badge), &raw mut threads[i]);
                kernel
                    .cancel_badged_sends::<TestBoard>(ptr::null_mut(), &raw mut endpoint, badge)
                    .unwrap();
                assert!(threads[i].wait_queue.is_null());
            }
            assert!(endpoint.badges.is_null());
            assert!(endpoint.waiters.head.is_null());
            assert!(!endpoint.sending);
        }
    }

    #[test]
    fn leaf_substitution_preserves_long_common_prefix_and_zero_badge() {
        let mut kernel = KernelState::test_storage();
        let mut endpoint = Endpoint::new();
        let mut threads: [Tcb; 65] = array::from_fn(|_| Tcb::new());
        // SAFETY: 相同低位前缀形成深树，逐个摘除内部节点后重新核对所有存活链接。
        unsafe {
            for (i, thread) in threads.iter_mut().enumerate() {
                thread.pending_send.badge = if i == 64 { 0 } else { 1 << i };
                thread.state = ThreadState::WaitSend;
                kernel.append_waiter(Endpoint::wait_queue(&raw mut endpoint), thread);
            }
            kernel.cancel_badged_sends::<TestBoard>(ptr::null_mut(), &raw mut endpoint, 0).unwrap();
            for i in 0..64 {
                KernelState::remove_waiter(&raw mut threads[i]);
                assert!((*endpoint.badge_slot(1 << i)).is_null());
                for (j, thread) in threads.iter_mut().enumerate().take(64).skip(i + 1) {
                    assert_eq!(*endpoint.badge_slot(1 << j), ptr::from_mut(thread));
                }
            }
            assert_eq!(endpoint.waiters.head, &raw mut threads[64]);
        }
    }
}
