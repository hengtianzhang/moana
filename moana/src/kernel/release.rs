// SPDX-License-Identifier: Apache-2.0
//! 同一时刻进入同一就绪队列的线程组成 FIFO 环，到期时整环接到队尾。

use core::ptr;

use moa_time::Tick;

use super::KernelState;
use super::queue::{Ready, Ring};
use crate::object::Tcb;

impl KernelState {
    pub(super) unsafe fn insert_release(&mut self, thread: *mut Tcb, deadline: Tick) {
        // SAFETY: thread 尚未排队。同组只有环首进入按截止点排序的双向链。
        unsafe {
            let key = (deadline, (*thread).domain, (*thread).priority);
            let mut previous = self.sched.release.waiting.tail;
            let mut next = ptr::null_mut();
            if !previous.is_null() && (*previous).release_key() > key {
                next = self.sched.release.waiting.head;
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
            self.sched.release.waiting.insert_between(previous, next, thread, thread);
            (*thread).release_leader = true;
        }
    }

    pub(crate) unsafe fn remove_release(&mut self, thread: *mut Tcb) {
        // SAFETY: 调用方保活线程，比较确认后才摘除预算等待队列成员。
        unsafe {
            if (*thread).release_at <= self.sched.release.released_through {
                return;
            }
            self.unlink_release(thread);
        }
    }

    #[inline(always)]
    pub(super) unsafe fn unlink_release(&mut self, thread: *mut Tcb) {
        // SAFETY: 线程已在预算等待队列中，组内链接有效且由本核独占。
        unsafe {
            let next = Ready::remove(thread);
            if (*thread).release_leader {
                let previous = (*thread).release_links.previous;
                if next == thread {
                    self.sched.release.waiting.unlink(thread, previous);
                } else {
                    self.sched.release.waiting.insert_between(
                        previous,
                        (*thread).release_links.next,
                        next,
                        next,
                    );
                    (*next).release_leader = true;
                }
                (*thread).release_leader = false;
            }
            (*thread).release_at = Tick::ZERO;
            (*thread).queued = false;
        }
    }

    pub(super) unsafe fn release_due(&mut self, now: Tick) {
        // SAFETY: 组内线程的域、优先级和截止点一致。修改它们前须先摘除线程。
        unsafe {
            let mut head = self.sched.release.waiting.head;
            loop {
                let next = (*head).release_links.next;
                let tail = (*head).ready_links.previous;
                self.append_ready(head, tail);
                (*head).release_leader = false;
                head = next;
                if head.is_null() || (*head).release_at > now {
                    break;
                }
            }
            self.sched.release.waiting.head = head;
            if head.is_null() {
                self.sched.release.waiting.tail = head;
            } else {
                (*head).release_links.previous = ptr::null_mut();
            }
            self.sched.release.released_through = now;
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
        let mut threads: [Tcb; 68] = array::from_fn(|_| Tcb::STOPPED);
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
            assert_eq!(kernel.sched.ready.queues[1][4].head, &raw mut threads[65]);
            assert_eq!(kernel.sched.ready.queues[0][5].head, &raw mut threads[2]);
            for i in (0..65).filter(|i| ![1, 2, 32].contains(i)) {
                assert_eq!(kernel.sched.ready.queues[0][4].head, &raw mut threads[i]);
                kernel.dequeue_ready(&raw mut threads[i]);
            }
            assert!(kernel.sched.ready.queues[0][4].tail.is_null());
            assert_eq!(
                kernel.tick::<TestBoard>(&raw mut threads[66], Tick::from(51)),
                &raw mut threads[66]
            );
            assert_eq!(kernel.sched.release.waiting.head, ptr::null_mut());
            assert_eq!(kernel.sched.ready.queues[0][4].head, &raw mut threads[67]);
        }
    }
}
