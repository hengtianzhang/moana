// SPDX-License-Identifier: Apache-2.0
//! Timing, binding, budget exhaustion, and deferred settlement of scheduling context.

use core::ptr;

use moa_time::{Tick, TickRate, TimeNs};
use moa_uapi::{FaultLabel, MessageInfo};

use crate::config::KernelConfig;
use crate::kernel::KernelState;
use crate::object::{Reply, SchedContext, Tcb, ThreadState};

impl KernelState {
    pub(crate) const fn tick_rate<C: KernelConfig>() -> TickRate {
        const { TickRate::new(C::COUNTER_FREQUENCY_HZ).expect("COUNTER_FREQUENCY_HZ must be nonzero") }
    }

    pub(crate) fn nanos_to_ticks<C: KernelConfig>(nanos: TimeNs, round_up: bool) -> Option<Tick> {
        let ticks = if round_up {
            Self::tick_rate::<C>().nanos_to_ticks_ceil(nanos)
        } else {
            Self::tick_rate::<C>().nanos_to_ticks_floor(nanos)
        }?;
        (ticks.value() <= u64::MAX / 4).then_some(ticks)
    }

    const fn max_reply_ticks<C: KernelConfig>() -> Tick {
        match Self::tick_rate::<C>().nanos_to_ticks_floor(TimeNs::from(u64::MAX)) {
            Some(ticks) => ticks,
            None => Tick::MAX,
        }
    }

    /// `now` is derived from this core's monotonic counter and is not earlier than the last
    /// accounting timestamp.
    #[inline(always)]
    pub(crate) unsafe fn account<C: KernelConfig>(&mut self, current: *mut Tcb, now: Tick) -> bool {
        let elapsed = now - self.sched.accounted_at;
        self.sched.accounted_at = now;
        if current.is_null() || elapsed == Tick::ZERO {
            return false;
        }
        // SAFETY: Entry saves the current thread context, SC, and the thread is
        // accessible only by this core.
        unsafe {
            let sc = (*current).sc;
            if !sc.is_null() && (*sc).charge(elapsed) {
                self.budget_exhausted::<C>(current, sc, now);
                return true;
            }
        }
        false
    }

    #[inline(never)]
    unsafe fn budget_exhausted<C: KernelConfig>(
        &mut self,
        current: *mut Tcb,
        sc: *mut SchedContext,
        now: Tick,
    ) {
        // SAFETY: The accounting entry point keeps the current thread and SC alive and has charged
        // the current usage.
        unsafe {
            self.sched.reschedule = true;
            let deadline = (*sc).refills.front().ready;
            if deadline > now
                && (*current).state == ThreadState::Runnable
                && (*sc).refills.is_periodic()
                && let Some(endpoint) = (*current).fault_endpoint(FaultLabel::Timeout)
            {
                let nanos = Self::tick_rate::<C>().saturating_ticks_to_nanos_floor((*sc).consumed);
                self.dequeue_scheduled(current);
                self.raise_timeout::<C>(current, endpoint, (*sc).badge, nanos);
                return;
            }
            self.refresh_sc_owner(current, current, deadline);
        }
    }

    pub(crate) unsafe fn yield_budget(&mut self, thread: *mut Tcb) {
        // SAFETY: Syscall timing completion, current thread's SC is configured.
        unsafe {
            let sc = (*thread).sc;
            if !sc.is_null() {
                (*sc).refills.surrender();
                if !(*sc).refills.is_periodic()
                    && (*sc).refills.ready(self.sched.accounted_at)
                    && !(*thread).queued
                    && self.sched.ready.is_empty(self.sched.domains.current)
                {
                    // This core has no other ready threads. After round-robin, the current SC has
                    // acquired a complete new time slice.
                    return;
                }
                self.refresh_sc(thread, sc);
            }
            self.sched.reschedule = true;
        }
    }

    pub(crate) unsafe fn bind_sc(
        &mut self,
        current: *mut Tcb,
        sc: *mut SchedContext,
        thread: *mut Tcb,
    ) {
        // SAFETY: Both sides have verified no conflicts. No changes to explicit
        // suspension or IPC waiting states.
        unsafe {
            (*sc).owner = thread;
            (*thread).sc = sc;
            if (*sc).refills.sporadic() && thread != current {
                (*sc).refills.unblock(self.sched.accounted_at);
            }
            self.refresh_sc(current, sc);
        }
    }

    pub(crate) unsafe fn unbind_sc_thread(&mut self, sc: *mut SchedContext) {
        // SAFETY: The queue node deletion is completed before the SC pointer is cleared.
        unsafe {
            let thread = (*sc).owner;
            if !thread.is_null() {
                self.dequeue_scheduled(thread);
                (*thread).sc = ptr::null_mut();
                (*sc).owner = ptr::null_mut();
            }
        }
    }

    pub(crate) unsafe fn refresh_sc(&mut self, current: *mut Tcb, sc: *mut SchedContext) {
        // SAFETY: SC and its owner belong to the same kernel, with stable linking.
        unsafe {
            let thread = (*sc).owner;
            // Unconfigured SC has no queued budget.
            if !thread.is_null() && (*sc).refills.is_configured() {
                self.refresh_sc_owner(current, thread, (*sc).refills.front().ready);
            }
        }
    }

    /// Update the queue position of the SC holder based on the configured ring-head cutoff point.
    ///
    /// # Safety
    ///
    /// The thread must hold a valid SC. Use the current refill ring to determine the deadline.
    pub(crate) unsafe fn refresh_sc_owner(
        &mut self,
        current: *mut Tcb,
        thread: *mut Tcb,
        deadline: Tick,
    ) {
        // SAFETY: The caller guarantees that the thread, SC, and queue are
        // exclusively owned by this core.
        unsafe {
            if (*thread).state != ThreadState::Runnable {
                self.dequeue_scheduled(thread);
            } else if deadline > self.sched.accounted_at {
                self.dequeue_scheduled(thread);
                self.sched.release.insert(thread, deadline);
            } else {
                self.remove_release(thread);
                if thread != current && !(*thread).queued {
                    (*thread).queued = true;
                    self.sched.ready.insert(thread, thread, false);
                }
            }
        }
    }

    pub(crate) unsafe fn consumed_ns<C: KernelConfig>(sc: *mut SchedContext) -> TimeNs {
        // SAFETY: SC is valid and exclusively owned by this core. Segment reads retain a count
        // exceeding the return value.
        unsafe {
            let ticks = (*sc).consumed.min(const { Self::max_reply_ticks::<C>() });
            (*sc).consumed -= ticks;
            Self::tick_rate::<C>().saturating_ticks_to_nanos_floor(ticks)
        }
    }

    #[inline]
    pub(crate) unsafe fn cancel_yield(thread: *mut Tcb) {
        // SAFETY: Delayed reads at both ends remain valid until the reference is dereferenced.
        unsafe {
            let sc = (*thread).yield_to;
            if sc.is_null() {
                return;
            }
            (*sc).yield_from = ptr::null_mut();
            (*thread).yield_to = ptr::null_mut();
            (*thread).yield_reply = false;
        }
    }

    pub(crate) unsafe fn complete_yield<C: KernelConfig>(thread: *mut Tcb) {
        // SAFETY: After reading the usage, write the response first, then
        // remove the deferred reference.
        unsafe {
            let sc = (*thread).yield_to;
            if sc.is_null() {
                return;
            }
            let consumed = Self::consumed_ns::<C>(sc);
            if (*thread).yield_reply {
                (*thread).frame.user.x[0] = 0;
                (*thread).frame.user.x[1] = MessageInfo::new(0, 1).value();
                (*thread).frame.user.x[2] = consumed.value();
            }
            Self::cancel_yield(thread);
        }
    }

    pub(crate) unsafe fn forget_sc<C: KernelConfig>(&mut self, sc: *mut SchedContext) {
        // SAFETY: Clear the release queue and all deferred references before object destruction.
        unsafe {
            self.unbind_sc_thread(sc);
            if !(*sc).notification.is_null() {
                (*(*sc).notification).sc = ptr::null_mut();
                (*sc).notification = ptr::null_mut();
            }
            Reply::clear_sc(sc);
            if !(*sc).yield_from.is_null() {
                Self::complete_yield::<C>((*sc).yield_from);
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
    use moa_time::{Tick, TimeNs};

    use crate::kernel::KernelState;
    use crate::object::{Notification, Refill, Reply, SchedContext, Tcb, ThreadState};

    #[test]
    fn consumed_time_preserves_ticks_beyond_one_reply() {
        let mut refills = [Refill::EMPTY; 2];

        let narrow = u64::MAX / 1_000_000_000;
        let maximum = u64::MAX / 16;
        // SAFETY: This test exclusively accesses the SC and its storage, performing two consecutive
        // reads of the same cumulative value.
        unsafe {
            let mut sc = SchedContext::new(refills.as_mut_ptr(), 2);
            for ticks in [narrow, narrow + 1, maximum, maximum + 3] {
                sc.consumed = Tick::from(ticks);
                assert_eq!(
                    KernelState::consumed_ns::<TestBoard<62_500_000>>(&raw mut sc),
                    TimeNs::from(ticks.min(maximum) * 16)
                );
                assert_eq!(
                    KernelState::consumed_ns::<TestBoard<62_500_000>>(&raw mut sc),
                    TimeNs::from(ticks.saturating_sub(maximum) * 16)
                );
                assert_eq!(sc.consumed, Tick::ZERO);
            }
        }
    }

    #[test]
    fn high_frequency_consumption_can_be_read_in_one_reply() {
        let mut refills = [Refill::EMPTY; 2];
        // SAFETY: This test has exclusive access to the SC and its refill ring.
        unsafe {
            let mut sc = SchedContext::new(refills.as_mut_ptr(), 2);
            sc.consumed = Tick::MAX;
            assert_eq!(
                KernelState::consumed_ns::<TestBoard<2_000_000_000>>(&raw mut sc),
                TimeNs::from(u64::MAX / 2)
            );
            assert_eq!(sc.consumed, Tick::ZERO);
        }
    }

    #[test]
    fn exhausted_budget_releases_and_yield_does_not_count_as_execution() {
        let mut thread = Tcb::new();
        let mut refills = [Refill::EMPTY; 2];
        let mut kernel = KernelState::test_storage();
        // SAFETY: SC array and thread maintain address stability, with all entry times
        // monotonically increasing.
        unsafe {
            let mut sc = SchedContext::new(refills.as_mut_ptr(), 2);
            sc.refills.configure(Tick::ZERO, Tick::from(10), Tick::from(100), 2, false, false);
            kernel.bind_sc(ptr::null_mut(), &raw mut sc, &raw mut thread);
            thread.state = ThreadState::Runnable;
            kernel.account::<TestBoard>(&raw mut thread, Tick::from(3));
            kernel.yield_budget(&raw mut thread);
            assert_eq!(
                kernel.finish_schedule::<TestBoard>(&raw mut thread, Tick::from(3)),
                (ptr::null_mut(), Tick::from(100))
            );
            assert_eq!(sc.consumed, Tick::from(3));
            assert_eq!(
                kernel.finish_schedule::<TestBoard>(ptr::null_mut(), Tick::from(99)),
                (ptr::null_mut(), Tick::from(100))
            );
            assert_eq!(
                kernel.finish_schedule::<TestBoard>(ptr::null_mut(), Tick::from(100)),
                (&raw mut thread, Tick::from(110))
            );
        }
    }

    #[test]
    fn deleting_sc_clears_bindings_and_completes_pending_consumption() {
        let mut owner = Tcb::new();
        let mut waiter = Tcb::new();
        let mut caller = Tcb::new();
        let mut notification = Notification::new();
        let mut reply = Reply::new();
        let mut refills = [Refill::EMPTY; 2];
        let mut kernel = KernelState::test_storage();
        // SAFETY: Construct a valid SC binding and deferred read chain, removing any occurrences
        // that happen after object destruction.
        unsafe {
            let mut sc = SchedContext::new(refills.as_mut_ptr(), 2);
            sc.refills.configure(Tick::ZERO, Tick::from(10), Tick::from(100), 2, false, false);
            kernel.bind_sc(ptr::null_mut(), &raw mut sc, &raw mut owner);
            sc.notification = &raw mut notification;
            notification.sc = &raw mut sc;
            caller.state = ThreadState::WaitReply;
            caller.reply = &raw mut reply;
            reply.thread = &raw mut caller;
            Reply::push(&raw mut reply, &raw mut sc);
            sc.consumed = Tick::from(7);
            waiter.yield_to = &raw mut sc;
            waiter.yield_reply = true;
            sc.yield_from = &raw mut waiter;
            kernel.forget_sc::<TestBoard>(&raw mut sc);
            assert!(owner.sc.is_null());
            assert!(notification.sc.is_null());
            assert!(sc.reply.is_null());
            assert!(Reply::unlink(&raw mut reply, true).is_null());
            assert!(waiter.yield_to.is_null());
            assert!(sc.yield_from.is_null());
            assert_eq!(waiter.frame.user.x[2], 7);
        }
    }

    #[test]
    fn sched_durations_round_to_ticks_and_respect_the_refill_limit() {
        {
            let narrow = u64::MAX / 62_500_000;
            for nanos in [0, 1, 16, 17, narrow, narrow + 1, u64::MAX] {
                assert_eq!(
                    KernelState::nanos_to_ticks::<TestBoard<62_500_000>>(
                        TimeNs::from(nanos),
                        false
                    ),
                    Some(Tick::from(nanos / 16))
                );
                assert_eq!(
                    KernelState::nanos_to_ticks::<TestBoard<62_500_000>>(TimeNs::from(nanos), true),
                    Some(Tick::from(nanos.div_ceil(16)))
                );
            }
        }
        assert_eq!(
            KernelState::nanos_to_ticks::<TestBoard>(TimeNs::from(u64::MAX / 4), true),
            Some(Tick::from(u64::MAX / 4))
        );
        assert_eq!(
            KernelState::nanos_to_ticks::<TestBoard>(TimeNs::from(u64::MAX / 4 + 1), false),
            None
        );
    }
}
