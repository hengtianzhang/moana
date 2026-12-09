// SPDX-License-Identifier: Apache-2.0
//! 按补充时刻分组的预算等待队列。

use core::ptr;

use moa_time::Tick;

use super::ready::ReadyQueues;
use crate::kernel::KernelState;
use crate::kernel::queue::{Ready, Release, Ring, ThreadQueue};
use crate::object::Tcb;

/// 按补充时刻排列的预算等待组，以及到期处理进度。
#[derive(Debug)]
pub(crate) struct ReleaseQueue {
    pub(crate) waiting: ThreadQueue<Release>,
    /// 上一次批量释放处理到的计数器时刻。
    pub(crate) released_through: Tick,
}

impl ReleaseQueue {
    pub(super) const fn new() -> Self {
        Self { waiting: ThreadQueue::EMPTY, released_through: Tick::ZERO }
    }

    pub(super) unsafe fn insert(&mut self, thread: *mut Tcb, deadline: Tick) {
        // SAFETY: thread 尚未排队。同组只有环首进入按截止点排序的双向链。
        unsafe {
            let key = (deadline, (*thread).domain, (*thread).priority);
            let mut previous = self.waiting.tail;
            let mut next = ptr::null_mut();
            if !previous.is_null() && (*previous).release_key() > key {
                next = self.waiting.head;
                previous = ptr::null_mut();
                while (*next).release_key() <= key {
                    previous = next;
                    next = (*next).release_links.next;
                }
            }
            (*thread).release_at = deadline;
            (*thread).queued = true;
            if !previous.is_null() && (*previous).release_key() == key {
                Ready::insert_before(previous, thread);
                return;
            }
            Ready::singleton(thread);
            self.waiting.insert_between(previous, next, thread, thread);
            (*thread).release_leader = true;
        }
    }

    #[inline(always)]
    pub(super) unsafe fn unlink(&mut self, thread: *mut Tcb) {
        // SAFETY: 线程已在预算等待队列中，组内链接有效且由本核独占。
        unsafe {
            let next = Ready::remove(thread);
            if (*thread).release_leader {
                let previous = (*thread).release_links.previous;
                if next == thread {
                    self.waiting.unlink(thread, previous);
                } else {
                    self.waiting.insert_between(previous, (*thread).release_links.next, next, next);
                    (*next).release_leader = true;
                }
                (*thread).release_leader = false;
            }
            (*thread).release_at = Tick::ZERO;
            (*thread).queued = false;
        }
    }

    pub(super) unsafe fn release_due(&mut self, ready: &mut ReadyQueues, now: Tick) {
        // SAFETY: 组内线程的域、优先级和截止点一致。修改它们前须先摘除线程。
        unsafe {
            let mut head = self.waiting.head;
            loop {
                let next = (*head).release_links.next;
                let tail = (*head).ready_links.previous;
                ready.insert(head, tail, false);
                (*head).release_leader = false;
                head = next;
                if head.is_null() || (*head).release_at > now {
                    break;
                }
            }
            self.waiting.head = head;
            if head.is_null() {
                self.waiting.tail = head;
            } else {
                (*head).release_links.previous = ptr::null_mut();
            }
            self.released_through = now;
        }
    }
}

impl KernelState {
    pub(crate) unsafe fn remove_release(&mut self, thread: *mut Tcb) {
        // SAFETY: 调用方保活线程，比较确认后才摘除预算等待队列成员。
        unsafe {
            if (*thread).release_at <= self.sched.release.released_through {
                return;
            }
            self.sched.release.unlink(thread);
        }
    }
}

impl Tcb {
    const fn release_key(&self) -> (Tick, u8, u8) {
        (self.release_at, self.domain, self.priority)
    }
}

#[cfg(test)]
mod tests {
    mod config {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/board.rs"));
    }

    use core::{array, ptr};

    use config::TestBoard;
    use moa_time::Tick;

    use super::Tcb;
    use crate::kernel::KernelState;
    use crate::object::{Refill, SchedContext, ThreadState};

    #[test]
    fn simultaneous_refills_append_fifo_and_dispatch_highest_active_priority() {
        let mut kernel = KernelState::test_storage();
        let mut threads: [Tcb; 68] = array::from_fn(|_| Tcb::new());
        let mut refills = [[Refill::EMPTY; 2]; 68];
        // SAFETY: 各线程独占自己的 SC，所有队列和预算数据在测试结束前地址稳定。
        unsafe {
            let mut sc = refills.each_mut().map(|r| SchedContext::new(r.as_mut_ptr(), 2));
            for i in 0..68 {
                let deadline = match i {
                    0 => 0,
                    67 => 51,
                    _ => 50,
                };
                sc[i].refills.configure(
                    Tick::from(deadline),
                    Tick::from(10),
                    Tick::from(100),
                    2,
                    false,
                    false,
                );
                threads[i].domain = u8::from(i == 65);
                threads[i].priority = if i == 66 { 255 } else { 4 };
                threads[i].state = ThreadState::Runnable;
                kernel.bind_sc(ptr::null_mut(), &raw mut sc[i], &raw mut threads[i]);
            }
            kernel.set_priority(ptr::null_mut(), &raw mut threads[2], 5);
            kernel.cancel_ipc(&raw mut threads[1]);
            kernel.unbind_sc_thread(&raw mut sc[32]);
            assert_eq!(
                kernel.tick::<TestBoard>(ptr::null_mut(), Tick::from(50)),
                &raw mut threads[66]
            );
            assert_eq!(kernel.next_deadline(&raw mut threads[66]), Some(Tick::from(51)));
            assert_eq!(kernel.sched.ready.domains[1].queues[4].head, &raw mut threads[65]);
            assert_eq!(kernel.sched.ready.domains[0].queues[5].head, &raw mut threads[2]);
            for i in (0..65).filter(|i| ![1, 2, 32].contains(i)) {
                assert_eq!(kernel.sched.ready.domains[0].queues[4].head, &raw mut threads[i]);
                kernel.dequeue_ready(&raw mut threads[i]);
            }
            assert!(kernel.sched.ready.domains[0].queues[4].tail.is_null());
            assert_eq!(
                kernel.tick::<TestBoard>(&raw mut threads[66], Tick::from(51)),
                &raw mut threads[66]
            );
            assert_eq!(kernel.sched.release.waiting.head, ptr::null_mut());
            assert_eq!(kernel.sched.ready.domains[0].queues[4].head, &raw mut threads[67]);
        }
    }

    #[test]
    fn release_queue_preserves_equal_deadlines_when_reordered_or_cancelled() {
        let mut kernel = KernelState::test_storage();
        let mut threads: [Tcb; 5] = array::from_fn(|_| Tcb::new());
        let mut refills = [[Refill::EMPTY; 2]; 5];
        // SAFETY: 线程、SC 与补充数组在队列排空前保持地址稳定。
        unsafe {
            let mut contexts = refills.each_mut().map(|r| SchedContext::new(r.as_mut_ptr(), 2));
            for (i, deadline) in [30, 20, 10, 20, 30].into_iter().enumerate() {
                contexts[i].refills.configure(
                    Tick::from(deadline),
                    Tick::from(1),
                    Tick::from(100),
                    2,
                    false,
                    false,
                );
                threads[i].state = ThreadState::Runnable;
                kernel.bind_sc(ptr::null_mut(), &raw mut contexts[i], &raw mut threads[i]);
            }
            assert_eq!(kernel.next_deadline(ptr::null_mut()), Some(Tick::from(10)));
            kernel.unbind_sc_thread(&raw mut contexts[4]);
            assert_eq!(kernel.sched.release.waiting.tail, &raw mut threads[0]);
            let ready = contexts[0].refills.configure(
                Tick::from(20),
                Tick::from(1),
                Tick::from(100),
                2,
                false,
                false,
            );
            kernel.refresh_sc_owner(ptr::null_mut(), &raw mut threads[0], ready);
            for (index, deadline) in [(2, 10), (1, 20), (3, 20), (0, 20)] {
                let first = kernel.sched.release.waiting.head;
                assert_eq!(first, &raw mut threads[index]);
                assert!((*first).release_links.previous.is_null());
                assert_eq!(kernel.next_deadline(ptr::null_mut()), Some(Tick::from(deadline)));
                kernel.remove_release(first);
            }
            assert_eq!(kernel.sched.release.waiting.head, ptr::null_mut());
            assert_eq!(kernel.sched.release.waiting.tail, ptr::null_mut());
            assert_eq!(kernel.next_deadline(ptr::null_mut()), None);
        }
    }
}
