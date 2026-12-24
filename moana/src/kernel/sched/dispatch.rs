// SPDX-License-Identifier: Apache-2.0
//! Per-core scheduling, dispatch and queue transitions.

use moa_time::Tick;

use super::domain::DomainSchedule;
use super::ready::ReadyQueues;
use super::release::ReleaseQueue;
use crate::config::KernelConfig;
use crate::kernel::KernelState;
use crate::object::{Tcb, ThreadState};

/// Per-core queues, domain schedule and CPU time accounting.
#[derive(Debug)]
#[repr(C)]
pub(crate) struct Scheduler {
    /// Last tick charged to the running thread.
    pub(crate) accounted_at: Tick,
    /// Whether the scheduler must select a thread again.
    pub(crate) reschedule: bool,
    /// Ready queues for each domain and their priority bitmaps.
    pub(crate) ready: ReadyQueues,
    /// Threads waiting for budget and the last tick processed.
    pub(crate) release: ReleaseQueue,
    /// Scheduling domain rotation table and current running window.
    pub(crate) domains: DomainSchedule,
}

impl Scheduler {
    pub(crate) const fn new() -> Self {
        Self {
            accounted_at: Tick::ZERO,
            reschedule: false,
            ready: ReadyQueues::new(),
            release: ReleaseQueue::new(),
            domains: DomainSchedule::new(),
        }
    }

    /// Return the earlier of the next budget release and the end of the domain window.
    #[inline(always)]
    pub(crate) fn wall_deadline(&self) -> Tick {
        self.domains.deadline.min(self.release.deadline())
    }

    #[inline(always)]
    pub(crate) fn deadline_with_budget(&self, amount: Tick) -> Tick {
        self.wall_deadline().min(self.accounted_at.saturating_add(amount))
    }
}

impl KernelState {
    /// Charge elapsed CPU time, then select the next thread and timer deadline.
    ///
    /// # Safety
    ///
    /// Exception entry must save the current thread. All scheduling objects must have stable
    /// addresses and be exclusively owned by this core.
    pub(crate) unsafe fn finish_schedule<C: KernelConfig>(
        &mut self,
        current: *mut Tcb,
        now: Tick,
    ) -> (*mut Tcb, Tick) {
        // SAFETY: First settle the current run count, then advance the queue and select a thread.
        unsafe {
            self.account::<C>(current, now);
            self.schedule_accounted::<C>(current, now)
        }
    }

    /// After settling the runtime according to `now`, return the selected thread and timer
    /// expiration point.
    pub(crate) unsafe fn schedule_accounted<C: KernelConfig>(
        &mut self,
        current: *mut Tcb,
        now: Tick,
    ) -> (*mut Tcb, Tick) {
        // SAFETY: Unified scheduling export serially maintains execution,
        // release, and domain queues.
        unsafe {
            if self.sched.domains.deadline != Tick::MAX && now >= self.sched.domains.deadline {
                self.advance_domain();
            }
            if self.sched.release.is_due(now) {
                self.sched.release.release_due(&mut self.sched.ready, now);
            }
            let selected = self.schedule(current);
            if selected.is_null() {
                return (selected, self.sched.wall_deadline());
            }
            // The scheduler selects only threads that hold a configured and expired budget.
            let sc = (*selected).sc;
            if selected != current && !(*sc).refills.sporadic() {
                (*sc).refills.unblock(now);
            }
            Self::complete_yield::<C>(selected);
            (selected, self.sched.deadline_with_budget((*sc).refills.front().amount))
        }
    }

    /// When the current thread can proceed directly, return its next budget, release,
    /// or domain window deadline.
    ///
    /// # Safety
    ///
    /// The caller has settled the budget. The thread, SC, and scheduling queue must be valid and
    /// exclusively owned by this core.
    #[inline(always)]
    pub(crate) unsafe fn continuation_deadline(&self, thread: &Tcb) -> Option<Tick> {
        if self.sched.reschedule
            || thread.state != ThreadState::Runnable
            || thread.queued
            || !thread.yield_to.is_null()
            || thread.domain != self.sched.domains.current
            || !self.highest_priority(thread.priority)
        {
            return None;
        }
        // SAFETY: The caller keeps the thread and its bound SC alive. This core exclusively owns
        // the refill queue.
        let sc = unsafe { thread.sc.as_ref() }?;
        if !sc.refills.is_configured() {
            return None;
        }
        // SAFETY: The SC's refill queue is known to be configured.
        let head = unsafe { sc.refills.front() };
        let now = self.sched.accounted_at;
        if head.ready > now {
            return None;
        }
        let deadline = self.sched.deadline_with_budget(head.amount);
        (deadline > now).then_some(deadline)
    }

    /// The next budget, release, or domain window deadline. Returns `Tick::MAX` if
    /// no deadline is specified.
    ///
    /// # Safety
    ///
    /// The current thread and release queue must be exclusively owned by this
    /// core and have valid links.
    pub(crate) unsafe fn next_deadline(&self, current: *mut Tcb) -> Tick {
        // SAFETY: The caller guarantees that all queues and SCs are valid.
        unsafe {
            if !current.is_null() {
                let sc = (*current).sc;
                if !sc.is_null() && (*sc).refills.is_configured() {
                    return self.sched.deadline_with_budget((*sc).refills.front().amount);
                }
            }
        }
        self.sched.wall_deadline()
    }

    /// Select the thread with the highest priority that has a budget. Return a null pointer to
    /// indicate this core should enter idle.
    ///
    /// # Safety
    ///
    /// The current thread and all ready queues, SC links must be valid and exclusively owned by
    /// this core.
    /// Finish time accounting and process all due refills before calling.
    pub(crate) unsafe fn schedule(&mut self, current: *mut Tcb) -> *mut Tcb {
        // SAFETY: The caller guarantees that the current thread and the ready queue are valid, and
        // all queue updates occur on this core.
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
            self.sched.ready.take_highest(self.sched.domains.current)
        }
    }

    /// Return true if no ready thread in the current domain outranks `priority`.
    #[inline(always)]
    pub(crate) fn highest_priority(&self, priority: u8) -> bool {
        self.sched.ready.no_higher_priority(self.sched.domains.current, priority)
    }

    /// Add runnable and budgeted threads to this core's ready queue.
    ///
    /// # Safety
    ///
    /// Threads and SC must satisfy the object validity requirements of this instance and must not
    /// be running on another kernel or queue.
    pub(crate) unsafe fn make_ready(&mut self, thread: *mut Tcb) {
        // SAFETY: The caller guarantees that the thread and SC are valid and
        // exclusively owned by this core.
        unsafe {
            (*thread).state = ThreadState::Runnable;
            self.enqueue_runnable::<false>(thread);
        }
    }

    /// Append the thread to its domain's ready queue.
    ///
    /// # Safety
    ///
    /// The thread and its reachable links must be valid and exclusively accessed by this core.
    pub(crate) unsafe fn enqueue_ready(&mut self, thread: *mut Tcb) {
        unsafe { self.enqueue::<false>(thread) }
    }

    /// On the active domain, insert at the head. Other domains still insert
    /// at the tail in FIFO order.
    pub(crate) unsafe fn enqueue_front(&mut self, thread: *mut Tcb) {
        unsafe { self.enqueue::<true>(thread) }
    }

    #[inline]
    unsafe fn enqueue<const FRONT: bool>(&mut self, thread: *mut Tcb) {
        // SAFETY: The caller guarantees that the thread and queue linkage is valid, and all updates
        // are performed during this core's exclusive period.
        unsafe {
            if (*thread).queued {
                if (*thread).release_at <= self.sched.release.released_through {
                    if FRONT && (*thread).domain == self.sched.domains.current {
                        self.sched.ready.move_to_front(thread);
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
        // SAFETY: Caller has confirmed the thread is runnable and is not in
        // the ready or released queue.
        unsafe {
            let sc = (*thread).sc;
            if sc.is_null() || !(*sc).refills.is_configured() {
                return;
            }
            let deadline = (*sc).refills.front().ready;
            if deadline > self.sched.accounted_at {
                self.sched.release.insert(thread, deadline);
                return;
            }
            (*thread).queued = true;
            let front = FRONT && (*thread).domain == self.sched.domains.current;
            self.sched.ready.insert(thread, thread, front);
        }
    }

    /// Remove queued threads in constant time.
    pub(crate) unsafe fn dequeue_ready(&mut self, thread: *mut Tcb) {
        // SAFETY: The caller maintains queue invariants, with thread and bidirectional links
        // exclusively owned by this instance.
        unsafe {
            if !(*thread).queued || (*thread).release_at > self.sched.release.released_through {
                return;
            }
            self.sched.ready.unlink(thread);
        }
    }

    /// Remove the thread's scheduling link, and return whether it was waiting
    /// for budget replenishment.
    #[inline(always)]
    pub(crate) unsafe fn dequeue_scheduled(&mut self, thread: *mut Tcb) -> bool {
        // SAFETY: The caller keeps the thread and queue links alive. A thread belongs to at most
        // one scheduling queue.
        unsafe {
            let pending = (*thread).release_at > self.sched.release.released_through;
            if pending {
                self.sched.release.unlink(thread);
            } else if (*thread).queued {
                self.sched.ready.unlink(thread);
            }
            pending
        }
    }

    /// Change the domain of the thread and reschedule it according to its original queuing state.
    #[inline(always)]
    pub(crate) unsafe fn set_thread_domain(
        &mut self,
        current: *mut Tcb,
        thread: *mut Tcb,
        domain: u8,
    ) {
        // SAFETY: The caller guarantees that the thread and domain are valid. First remove the
        // thread from the old domain queue, then transition the domain.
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
    mod config {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/board.rs"));
    }

    use core::ptr;

    use config::TestBoard;
    use moa_time::Tick;

    use crate::kernel::KernelState;
    use crate::object::{Refill, SchedContext, Tcb, ThreadState};

    #[test]
    fn current_keeps_equal_priority_cpu_until_slice_expiry() {
        let mut first = Tcb::new();
        let mut second = Tcb::new();
        let mut first_refills = [Refill::EMPTY; 2];
        let mut second_refills = [Refill::EMPTY; 2];
        let mut kernel = KernelState::test_storage();
        // SAFETY: All test objects reside on the stack with stable lifetime. The scheduler holds
        // exclusive access to all links.
        unsafe {
            let mut first_sc = SchedContext::new(first_refills.as_mut_ptr(), 2);
            let mut second_sc = SchedContext::new(second_refills.as_mut_ptr(), 2);
            first_sc.refills.configure(Tick::ZERO, Tick::from(10), Tick::ZERO, 2, false, false);
            second_sc.refills.configure(Tick::ZERO, Tick::from(10), Tick::ZERO, 2, false, false);
            kernel.bind_sc(ptr::null_mut(), &raw mut first_sc, &raw mut first);
            kernel.bind_sc(ptr::null_mut(), &raw mut second_sc, &raw mut second);
            first.state = ThreadState::Runnable;
            kernel.make_ready(&raw mut second);
            assert_eq!(
                kernel.finish_schedule::<TestBoard>(&raw mut first, Tick::from(3)),
                (&raw mut first, Tick::from(10))
            );
            assert_eq!(
                kernel.finish_schedule::<TestBoard>(&raw mut first, Tick::from(10)),
                (&raw mut second, Tick::from(20))
            );
            assert_eq!(first_sc.consumed, Tick::from(10));
            assert_eq!(second_sc.consumed, Tick::ZERO);
        }
    }

    #[test]
    fn unrelated_yield_allows_current_thread_to_continue() {
        let mut current = Tcb::new();
        let mut waiter = Tcb::new();
        let mut current_refills = [Refill::EMPTY; 2];
        let mut target_refills = [Refill::EMPTY; 2];
        let mut kernel = KernelState::test_storage();
        // SAFETY: Threads, SC, and deferred read links are valid during checks.
        unsafe {
            let mut running = SchedContext::new(current_refills.as_mut_ptr(), 2);
            running.refills.configure(Tick::ZERO, Tick::from(10), Tick::ZERO, 2, false, false);
            kernel.bind_sc(&raw mut current, &raw mut running, &raw mut current);
            current.state = ThreadState::Runnable;
            let mut target = SchedContext::new(target_refills.as_mut_ptr(), 2);
            waiter.yield_to = &raw mut target;
            target.yield_from = &raw mut waiter;
            assert_eq!(kernel.continuation_deadline(&current), Some(Tick::from(10)));
            assert_eq!(target.yield_from, &raw mut waiter);
        }
    }
}
