// SPDX-License-Identifier: Apache-2.0
//! 一次内核入口的线程选择与就绪队列操作。

use core::ptr;

use moa_time::Tick;

use super::KernelState;
use crate::object::{Tcb, ThreadState};

impl KernelState {
    /// 把可运行且具有预算的线程加入本核就绪队列。
    ///
    /// # Safety
    ///
    /// 线程和 SC 必须满足本实例的对象有效性要求，不能正在其他内核或队列上运行。
    pub(crate) unsafe fn make_ready(&mut self, thread: *mut Tcb) {
        // SAFETY: 调用方保证线程和 SC 有效，并由本核独占。
        unsafe {
            (*thread).state = ThreadState::Runnable;
            self.enqueue_runnable::<false>(thread);
        }
    }

    /// 选择最高优先级的有预算线程，返回空指针表示本核应进入 idle。
    ///
    /// # Safety
    ///
    /// 当前线程及所有就绪队列、SC 链接必须有效且由本核独占。
    /// 调用前应完成时间记账并处理已经到期的补充。
    pub(crate) unsafe fn schedule(&mut self, current: *mut Tcb) -> *mut Tcb {
        // SAFETY: 调用方保证当前线程和就绪队列有效，队列更新均在本核执行。
        unsafe {
            if !current.is_null() {
                let thread = current;
                let sc = (*thread).sc;
                if !self.sched.reschedule
                    && (*thread).state == ThreadState::Runnable
                    && (*thread).domain == self.sched.domains.current
                    && !sc.is_null()
                    && (*sc).refills.ready(self.sched.accounted_at)
                    && self.highest_priority((*thread).priority)
                {
                    self.dequeue_ready(thread);
                    return thread;
                }
                if self.sched.reschedule {
                    self.enqueue_ready(thread);
                } else {
                    self.enqueue_front(thread);
                }
            }
            self.sched.reschedule = false;
            let domain = usize::from(self.sched.domains.current);
            if self.sched.ready.groups[domain] != 0 {
                let group = moa_align::floor_log2(self.sched.ready.groups[domain]) as usize;
                let priority = group * 64
                    + moa_align::floor_log2(self.sched.ready.bitmap[domain][group]) as usize;
                let thread = self.sched.ready.queues[domain][priority].head;
                self.dequeue_ready(thread);
                return thread;
            }
        }
        ptr::null_mut()
    }

    /// 当前域所有就绪线程的优先级是否不高于指定值。
    #[inline(always)]
    pub(crate) fn highest_priority(&self, priority: u8) -> bool {
        let domain = usize::from(self.sched.domains.current);
        let group = usize::from(priority) / 64;
        let groups = self.sched.ready.groups[domain];
        if groups == 0 {
            return true;
        }
        if groups >> (group + 1) != 0 {
            return false;
        }
        let above = u64::MAX.checked_shl(u32::from(priority % 64) + 1).unwrap_or(0);
        self.sched.ready.bitmap[domain][group] & above == 0
    }

    /// 把线程插入其所属域的就绪队列尾部。
    ///
    /// # Safety
    ///
    /// 线程及其可达链接必须有效，且由本核独占访问。
    pub(crate) unsafe fn enqueue_ready(&mut self, thread: *mut Tcb) {
        unsafe { self.enqueue::<false>(thread) }
    }

    /// 在活动域首插，其他域仍按 FIFO 尾插。
    pub(crate) unsafe fn enqueue_front(&mut self, thread: *mut Tcb) {
        unsafe { self.enqueue::<true>(thread) }
    }

    #[inline]
    unsafe fn enqueue<const FRONT: bool>(&mut self, thread: *mut Tcb) {
        // SAFETY: 调用者保证线程与队列链接有效，所有更新在本核独占期间执行。
        unsafe {
            if (*thread).queued {
                if (*thread).release_at <= self.sched.release.released_through {
                    if FRONT && (*thread).domain == self.sched.domains.current {
                        let domain = usize::from((*thread).domain);
                        let priority = usize::from((*thread).priority);
                        let queue = &mut self.sched.ready.queues[domain][priority];
                        if queue.head != thread {
                            queue.unlink(thread, (*thread).ready_links.previous);
                            queue.insert_between(ptr::null_mut(), queue.head, thread, thread);
                            (*thread).release_at = Tick::ZERO;
                        }
                    }
                    return;
                }
                if (*thread).release_at > self.sched.accounted_at {
                    return;
                }
                self.remove_release(thread);
            }
            if (*thread).state == ThreadState::Runnable {
                self.enqueue_runnable::<FRONT>(thread);
            }
        }
    }

    #[inline]
    unsafe fn enqueue_runnable<const FRONT: bool>(&mut self, thread: *mut Tcb) {
        // SAFETY: 调用者已确认线程可运行，且不在就绪或释放队列中。
        unsafe {
            let sc = (*thread).sc;
            if sc.is_null() || !(*sc).refills.is_configured() {
                return;
            }
            let deadline = (*sc).refills.front().ready;
            if deadline > self.sched.accounted_at {
                self.queue_refill(thread, deadline);
                return;
            }
            (*thread).queued = true;
            self.insert_ready::<FRONT>(thread, thread);
        }
    }

    /// 把同域同优先级的一段 FIFO 链一次接到就绪队列尾部。
    #[inline]
    pub(super) unsafe fn append_ready(&mut self, head: *mut Tcb, tail: *mut Tcb) {
        unsafe { self.insert_ready::<false>(head, tail) }
    }

    #[inline]
    unsafe fn insert_ready<const FRONT: bool>(&mut self, head: *mut Tcb, tail: *mut Tcb) {
        // SAFETY: 调用者持有整段链，所有节点均已标记排队，段内的双向链接有效。
        unsafe {
            let domain = usize::from((*head).domain);
            let priority = usize::from((*head).priority);
            let front = FRONT && (*head).domain == self.sched.domains.current;
            let queue = &mut self.sched.ready.queues[domain][priority];
            if front {
                queue.insert_between(ptr::null_mut(), queue.head, head, tail);
            } else {
                queue.insert_between(queue.tail, ptr::null_mut(), head, tail);
            }
            self.sched.ready.bitmap[domain][priority / 64] |= 1 << (priority % 64);
            self.sched.ready.groups[domain] |= 1 << (priority / 64);
        }
    }

    /// 常数时间移除已排队线程。
    pub(crate) unsafe fn dequeue_ready(&mut self, thread: *mut Tcb) {
        // SAFETY: 调用方保持队列不变量，thread 及双向链接均由本实例独占。
        unsafe {
            if !(*thread).queued || (*thread).release_at > self.sched.release.released_through {
                return;
            }
            self.unlink_ready(thread);
        }
    }

    /// 摘除线程的调度链接，返回它是否在等待预算补充。
    #[inline(always)]
    pub(crate) unsafe fn dequeue_scheduled(&mut self, thread: *mut Tcb) -> bool {
        // SAFETY: 调用方保活线程和队列链接，线程最多属于一个调度队列。
        unsafe {
            let pending = (*thread).release_at > self.sched.release.released_through;
            if pending {
                self.unlink_release(thread);
            } else if (*thread).queued {
                self.unlink_ready(thread);
            }
            pending
        }
    }

    #[inline(always)]
    unsafe fn unlink_ready(&mut self, thread: *mut Tcb) {
        // SAFETY: 线程已在就绪队列中，双向链接有效且由本核独占。
        unsafe {
            let domain = usize::from((*thread).domain);
            let priority = usize::from((*thread).priority);
            let queue = &mut self.sched.ready.queues[domain][priority];
            queue.unlink(thread, (*thread).ready_links.previous);
            (*thread).queued = false;
            (*thread).release_at = Tick::ZERO;
            if queue.head.is_null() {
                self.sched.ready.bitmap[domain][priority / 64] &= !(1 << (priority % 64));
                if self.sched.ready.bitmap[domain][priority / 64] == 0 {
                    self.sched.ready.groups[domain] &= !(1 << (priority / 64));
                }
            }
        }
    }

    /// 变更线程所属域，并按原来的排队状态重新调度。
    #[inline(always)]
    pub(crate) unsafe fn set_thread_domain(
        &mut self,
        current: *mut Tcb,
        thread: *mut Tcb,
        domain: u8,
    ) {
        // SAFETY: 调用方保证线程和域有效。先从旧域队列摘除，再改域。
        unsafe {
            let pending = self.dequeue_scheduled(thread);
            (*thread).domain = domain;
            if (pending || thread != current) && (*thread).state == ThreadState::Runnable {
                self.enqueue_runnable::<false>(thread);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use core::{array, ptr};

    use moa_time::Tick;

    use crate::kernel::KernelState;
    use crate::object::{Refill, SchedContext, Tcb, ThreadState};

    #[test]
    fn enqueue_front_preserves_active_and_inactive_domain_order() {
        let mut kernel = KernelState::test_storage();
        let mut threads: [Tcb; 5] = array::from_fn(|_| Tcb::STOPPED);
        let mut refills = [[Refill::EMPTY; 2]; 5];
        // SAFETY: 所有线程、SC 和补充数组在两个域的队列排空之前保持有效。
        unsafe {
            let mut contexts = refills.each_mut().map(|r| SchedContext::new(r.as_mut_ptr(), 2));
            for (i, thread) in threads.iter_mut().enumerate() {
                contexts[i].refills.configure(
                    Tick::ZERO,
                    Tick::from(10),
                    Tick::ZERO,
                    2,
                    false,
                    false,
                );
                thread.domain = u8::from(i >= 3);
                kernel.bind_sc(ptr::null_mut(), &raw mut contexts[i], thread);
                thread.state = ThreadState::Runnable;
                kernel.enqueue_front(thread);
            }
            // 活动域初始次序为 2、1、0，非活动域为 3、4。
            kernel.enqueue_front(&raw mut threads[1]);
            kernel.enqueue_front(&raw mut threads[1]);
            kernel.enqueue_front(&raw mut threads[4]);
            for (domain, order) in [(0, &[1, 2, 0][..]), (1, &[3, 4][..])] {
                for &i in order {
                    let thread = &raw mut threads[i];
                    assert_eq!(kernel.sched.ready.queues[domain][0].head, thread);
                    assert!(threads[i].ready_links.previous.is_null());
                    kernel.dequeue_ready(thread);
                }
                assert!(kernel.sched.ready.queues[domain][0].tail.is_null());
                assert_eq!(kernel.sched.ready.bitmap[domain][0], 0);
                assert_eq!(kernel.sched.ready.groups[domain], 0);
            }
        }
    }
}
