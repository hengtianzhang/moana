// SPDX-License-Identifier: Apache-2.0
//! Ready queue indexed by domain and priority.

use core::{ptr, slice};

use moa_time::Tick;

use crate::kernel::queue::ReadyQueue;
use crate::object::Tcb;

#[derive(Debug)]
#[repr(C, align(16))]
pub(super) struct ReadyBitmap {
    /// Each bit represents a priority within the group.
    pub(super) bits: [u64; 4],
    /// Each bit indicates whether a group has a non-empty queue.
    pub(super) groups: u8,
}

/// Priority bitmap and FIFO for a scheduling domain.
#[derive(Debug)]
#[repr(C, align(32))]
pub(crate) struct ReadyDomain {
    pub(super) bitmap: ReadyBitmap,
    pub(super) queues: [ReadyQueue; 256],
}

#[derive(Debug)]
pub(crate) struct ReadyQueues {
    pub(super) domains: &'static mut [ReadyDomain],
}

impl ReadyQueues {
    pub(super) const fn new() -> Self {
        Self { domains: &mut [] }
    }

    /// # Safety
    ///
    /// `storage` must be aligned, allocated by domain count, zeroed, and remain valid and exclusive
    /// during kernel execution.
    pub(crate) const unsafe fn from_storage(storage: *mut ReadyDomain, domains: usize) -> Self {
        // SAFETY: Clear indicates an empty queue and cleared bitmap, allocate range meeting slice
        // requirements for range and alignment.
        Self { domains: unsafe { slice::from_raw_parts_mut(storage, domains) } }
    }

    #[inline(always)]
    pub(crate) fn is_empty(&self, domain: u8) -> bool {
        self.domains[usize::from(domain)].bitmap.groups == 0
    }

    /// Return true if no ready thread in `domain` outranks `priority`.
    #[inline(always)]
    pub(super) fn no_higher_priority(&self, domain: u8, priority: u8) -> bool {
        let ready = &self.domains[usize::from(domain)];
        let group = usize::from(priority) / 64;
        let groups = ready.bitmap.groups;
        if groups == 0 {
            return true;
        }
        let candidates = groups >> group;
        if candidates == 0 {
            return true;
        }
        if candidates > 1 {
            return false;
        }
        let above = (u64::MAX << (priority % 64)) << 1;
        ready.bitmap.bits[group] & above == 0
    }

    /// Retrieve the thread with the highest priority and earliest enqueue time
    /// within a specified domain.
    #[inline]
    pub(super) unsafe fn take_highest(&mut self, domain: u8) -> *mut Tcb {
        let ready = &mut self.domains[usize::from(domain)];
        let groups = ready.bitmap.groups;
        if groups == 0 {
            return ptr::null_mut();
        }
        let group = moa_align::floor_log2(groups) as usize;
        let priority = group * 64 + moa_align::floor_log2(ready.bitmap.bits[group]) as usize;
        let queue = &mut ready.queues[priority];
        let thread = queue.head;
        // SAFETY: The bitmap marks only non-empty queues. The caller holds exclusive linkage.
        unsafe {
            queue.unlink(thread, ptr::null_mut());
            let empty = queue.head.is_null();
            Self::finish_unlink(ready, thread, priority, empty);
        }
        thread
    }

    /// Move threads from the ready queue to the head of the same-priority queue.
    #[inline]
    pub(super) unsafe fn move_to_front(&mut self, thread: *mut Tcb) {
        // SAFETY: The thread and its associated ready queue are exclusively owned by the caller.
        unsafe {
            let ready = &mut self.domains[usize::from((*thread).domain)];
            let priority = usize::from((*thread).priority);
            let queue = &mut ready.queues[priority];
            if queue.head != thread {
                queue.unlink(thread, (*thread).ready_links.previous);
                queue.insert_between(ptr::null_mut(), queue.head, thread, thread);
                (*thread).release_at = Tick::ZERO;
            }
        }
    }

    #[inline]
    pub(super) unsafe fn insert(&mut self, head: *mut Tcb, tail: *mut Tcb, front: bool) {
        // SAFETY: Caller holds the entire chain, all nodes are marked for queuing, and the
        // bidirectional links within the segment are valid.
        unsafe {
            let ready = &mut self.domains[usize::from((*head).domain)];
            let priority = usize::from((*head).priority);
            let queue = &mut ready.queues[priority];
            if front {
                queue.insert_between(ptr::null_mut(), queue.head, head, tail);
            } else {
                queue.insert_between(queue.tail, ptr::null_mut(), head, tail);
            }
            ready.bitmap.bits[priority / 64] |= 1 << (priority % 64);
            ready.bitmap.groups |= 1 << (priority / 64);
        }
    }

    #[inline(always)]
    pub(super) unsafe fn unlink(&mut self, thread: *mut Tcb) {
        // SAFETY: The thread is in the ready queue, with valid bidirectional links and exclusively
        // owned by this core.
        unsafe {
            let ready = &mut self.domains[usize::from((*thread).domain)];
            let priority = usize::from((*thread).priority);
            let queue = &mut ready.queues[priority];
            queue.unlink(thread, (*thread).ready_links.previous);
            let empty = queue.head.is_null();
            Self::finish_unlink(ready, thread, priority, empty);
        }
    }

    #[inline(always)]
    unsafe fn finish_unlink(
        ready: &mut ReadyDomain,
        thread: *mut Tcb,
        priority: usize,
        empty: bool,
    ) {
        // SAFETY: The caller has just removed the thread from the corresponding queue and still
        // holds exclusive access to the thread and bitmap.
        unsafe {
            (*thread).queued = false;
            (*thread).release_at = Tick::ZERO;
        }
        if empty {
            let group = priority / 64;
            let bitmap = &mut ready.bitmap.bits[group];
            *bitmap &= !(1 << (priority % 64));
            if *bitmap == 0 {
                ready.bitmap.groups &= !(1 << group);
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
    fn priority_comparison_respects_group_boundaries() {
        let mut kernel = KernelState::test_storage();
        let ready = &mut kernel.sched.ready;
        for candidate in [0, 63, 64, 127, 128, 191, 192, 255] {
            ready.domains[0].bitmap.bits = [0; 4];
            ready.domains[0].bitmap.groups = 1 << (candidate / 64);
            ready.domains[0].bitmap.bits[candidate / 64] = 1 << (candidate % 64);
            for priority in 0..=u8::MAX {
                assert_eq!(
                    ready.no_higher_priority(0, priority),
                    usize::from(priority) >= candidate
                );
            }
        }
    }

    #[test]
    fn enqueue_front_preserves_active_and_inactive_domain_order() {
        let mut kernel = KernelState::test_storage();
        let mut threads: [Tcb; 5] = array::from_fn(|_| Tcb::new());
        let mut refills = [[Refill::EMPTY; 2]; 5];
        // SAFETY: All threads, SCs and refill arrays remain valid until the
        // queues in both domains drain.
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
            // Active domain initial order is 2, 1, 0. Inactive domains are 3, 4.
            kernel.enqueue_front(&raw mut threads[1]);
            kernel.enqueue_front(&raw mut threads[1]);
            kernel.enqueue_front(&raw mut threads[4]);
            for (domain, order) in [(0, &[1, 2, 0][..]), (1, &[3, 4][..])] {
                for &i in order {
                    let thread = &raw mut threads[i];
                    assert_eq!(kernel.sched.ready.domains[domain].queues[0].head, thread);
                    assert!(threads[i].ready_links.previous.is_null());
                    kernel.dequeue_ready(thread);
                }
                assert!(kernel.sched.ready.domains[domain].queues[0].tail.is_null());
                assert_eq!(kernel.sched.ready.domains[domain].bitmap.bits[0], 0);
                assert_eq!(kernel.sched.ready.domains[domain].bitmap.groups, 0);
            }
        }
    }
}
