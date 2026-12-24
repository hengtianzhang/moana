// SPDX-License-Identifier: Apache-2.0
//! Fixed-capacity MCS refill ring. Merging can delay budget availability but must
//! never release budget early.

use moa_time::Tick;

/// A budget refill in hardware ticks.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Refill {
    /// Earliest time at which the budget is available.
    pub(crate) ready: Tick,
    /// Available budget.
    pub(crate) amount: Tick,
}

/// Fixed-capacity budget refill ring. Entries follow the scheduling context header.
///
/// The head of a configured ring always has positive budget. In round-robin mode, the second entry
/// records the consumed portion and may be zero.
#[repr(C)]
#[derive(Debug)]
pub(crate) struct RefillQueue {
    entries: *mut Refill,
    // The low bit is the sporadic flag. The other bits encode the capacity.
    config: usize,
    head: usize,
    length: usize,
    // Refill period in ticks. Zero selects round-robin time slicing.
    period: Tick,
}

impl RefillQueue {
    /// Record the refill array's address and capacity. Its backing storage need
    /// only be valid when accessed.
    pub(super) const fn new(entries: *mut Refill, capacity: usize) -> Self {
        Self { entries, config: capacity << 1, head: 0, length: 0, period: Tick::ZERO }
    }

    /// # Safety
    ///
    /// `queue` must be zeroed and exclusively accessible. `entries` must point to at least
    /// `capacity` slots. Keep the array at a stable address with exclusive
    /// access for the ring's lifetime.
    pub(super) const unsafe fn init_zeroed(
        queue: *mut Self,
        entries: *mut Refill,
        capacity: usize,
    ) {
        // SAFETY: The remaining header fields are zero. The caller
        // guarantees a valid trailing array.
        unsafe {
            (&raw mut (*queue).entries).write(entries);
            (&raw mut (*queue).config).write(capacity << 1);
        }
    }

    pub(crate) const fn is_configured(&self) -> bool {
        self.length != 0
    }

    pub(crate) const fn is_periodic(&self) -> bool {
        self.period.value() != 0
    }

    const fn capacity(&self) -> usize {
        self.config >> 1
    }

    pub(crate) const fn sporadic(&self) -> bool {
        self.config & 1 != 0
    }

    /// Read the head entry.
    ///
    /// # Safety
    ///
    /// The refill ring must be configured and the array valid and exclusively accessible.
    #[inline(always)]
    pub(crate) unsafe fn front(&self) -> &Refill {
        // SAFETY: A configured refill ring has at least one valid entry.
        unsafe { &*self.entries.add(self.head) }
    }

    /// Whether budget is available for use now.
    ///
    /// # Safety
    ///
    /// The configured refill array must be valid and exclusively accessible.
    #[inline(always)]
    pub(crate) unsafe fn ready(&self, now: Tick) -> bool {
        if !self.is_configured() {
            return false;
        }
        // SAFETY: The refill ring is configured. The caller guarantees a valid array.
        unsafe { self.front() }.ready <= now
    }

    const fn next_refill(&self, index: usize) -> usize {
        if index + 1 == self.capacity() { 0 } else { index + 1 }
    }

    // Both head and offset are below capacity, so the physical index wraps at most once.
    const fn refill_index(&self, offset: usize) -> usize {
        let index = self.head + offset;
        if index >= self.capacity() { index - self.capacity() } else { index }
    }

    unsafe fn pop_refill(&mut self) -> Refill {
        // SAFETY: The caller has exclusive access to a nonempty ring.
        unsafe {
            let refill = *self.entries.add(self.head);
            self.head = self.next_refill(self.head);
            self.length -= 1;
            refill
        }
    }

    unsafe fn append_refill(&mut self, refill: Refill) {
        // SAFETY: The caller guarantees at least one free slot in the ring.
        unsafe {
            *self.entries.add(self.refill_index(self.length)) = refill;
            self.length += 1;
        }
    }

    unsafe fn schedule_used(&mut self, refill: Refill) {
        // SAFETY: Every operation preserves the ring capacity and total budget invariants.
        unsafe {
            if self.length == 0 {
                self.append_refill(refill);
                return;
            }
            let tail = &mut *self.entries.add(self.refill_index(self.length - 1));
            if tail.ready.saturating_add(tail.amount) >= refill.ready {
                tail.amount += refill.amount;
            } else if self.length < self.capacity() {
                self.append_refill(refill);
            } else {
                tail.ready = refill.ready - tail.amount;
                tail.amount += refill.amount;
            }
        }
    }

    /// Configure the refill ring and return the time at which the head budget becomes available.
    ///
    /// # Safety
    ///
    /// `budget` must be positive. `capacity` must be at least two and at most the number of
    /// allocated slots.
    /// When `preserve` is true, the ring must be configured and the old budget accounted for.
    pub(crate) unsafe fn configure(
        &mut self,
        now: Tick,
        budget: Tick,
        period: Tick,
        capacity: usize,
        sporadic: bool,
        preserve: bool,
    ) -> Tick {
        // SAFETY: The caller validated the budget and capacity and finished
        // accounting for the old SC.
        unsafe {
            let initial = if preserve {
                let head = self.front();
                Refill { ready: head.ready.max(now), amount: head.amount.min(budget) }
            } else {
                Refill { ready: now, amount: budget }
            };
            self.head = 0;
            self.config = (capacity << 1) | usize::from(sporadic);
            self.period = period;
            *self.entries = initial;
            self.length = if period == Tick::ZERO || initial.amount < budget {
                self.entries.add(1).write(Refill {
                    ready: initial.ready.saturating_add(period),
                    amount: budget - initial.amount,
                });
                2
            } else {
                1
            };
            initial.ready
        }
    }

    #[inline(always)]
    pub(super) unsafe fn charge(&mut self, usage: Tick) -> bool {
        // SAFETY: The refill ring is configured and usage is nonzero. Consumed budget
        // returns to this same ring.
        unsafe {
            if self.period == Tick::ZERO {
                let head = &mut *self.entries;
                let tail = &mut *self.entries.add(1);
                if usage >= head.amount {
                    let budget = head.amount + tail.amount;
                    let remaining = Tick::from((usage - head.amount).value() % budget.value());
                    head.amount = budget - remaining;
                    tail.amount = remaining;
                    return true;
                }
                head.amount -= usage;
                tail.amount += usage;
                return false;
            }
            self.charge_periodic(usage)
        }
    }

    #[inline(never)]
    unsafe fn charge_periodic(&mut self, mut usage: Tick) -> bool {
        // SAFETY: The periodic SC exclusively owns a nonempty refill ring.
        unsafe {
            let exhausted = usage >= (*self.entries.add(self.head)).amount;
            loop {
                let head = &*self.entries.add(self.head);
                // Advance a single-entry ring in bulk to avoid iterating over every
                // period after a late interrupt.
                if self.length == 1 && usage >= head.amount {
                    let amount = head.amount;
                    let periods = usage.value() / amount.value();
                    (*self.entries.add(self.head)).ready =
                        head.ready.saturating_add(self.period.saturating_mul(periods));
                    usage = Tick::from(usage.value() % amount.value());
                } else {
                    let used = usage.min(head.amount);
                    let replenishment =
                        Refill { ready: head.ready.saturating_add(self.period), amount: used };
                    if used == head.amount {
                        self.pop_refill();
                    } else {
                        let current = &mut *self.entries.add(self.head);
                        current.amount -= used;
                        current.ready = current.ready.saturating_add(used);
                    }
                    self.schedule_used(replenishment);
                    usage -= used;
                }
                if usage == Tick::ZERO {
                    return exhausted;
                }
            }
        }
    }

    pub(crate) unsafe fn unblock(&mut self, now: Tick) {
        if !self.is_periodic() {
            return;
        }
        // SAFETY: Only configured rings have nonzero periods. The caller
        // exclusively owns the refill array.
        unsafe {
            if self.front().ready > now {
                return;
            }
            (*self.entries.add(self.head)).ready = now;
            while self.length > 1 {
                let head = &*self.entries.add(self.head);
                let next = &*self.entries.add(self.next_refill(self.head));
                if next.ready > head.ready.saturating_add(head.amount) {
                    break;
                }
                self.pop_refill();
                let merged = &mut *self.entries.add(self.head);
                merged.ready = head.ready;
                merged.amount += head.amount;
            }
        }
    }

    /// # Safety
    ///
    /// The refill ring must be configured. The caller must have exclusive
    /// access to a valid refill array.
    pub(crate) unsafe fn surrender(&mut self) {
        // SAFETY: The caller exclusively owns the nonempty refill ring.
        unsafe {
            if self.period == Tick::ZERO {
                // A round-robin SC always has two refills, one for the current slice and one for
                // the consumed portion.
                let used = &mut *self.entries.add(1);
                (*self.entries).amount += used.amount;
                used.amount = Tick::ZERO;
            } else {
                let mut refill = self.pop_refill();
                refill.ready = refill.ready.saturating_add(self.period);
                self.schedule_used(refill);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use moa_sizes::Sizes;
    use moa_time::Tick;

    use super::{Refill, RefillQueue};
    use crate::object::SchedContext;

    impl Refill {
        /// Empty refill entry.
        pub(crate) const EMPTY: Self = Self { ready: Tick::ZERO, amount: Tick::ZERO };
    }

    impl RefillQueue {
        unsafe fn budget(&self) -> Tick {
            let mut sum = Tick::ZERO;
            // SAFETY: Read only valid entries in the ring.
            unsafe {
                for offset in 0..self.length {
                    sum += (*self.entries.add(self.refill_index(offset))).amount;
                }
            }
            sum
        }
    }

    #[test]
    fn configure_updates_capacity_and_sporadic_flag_together() {
        assert!(size_of::<SchedContext>() + 2 * size_of::<Refill>() <= usize::SZ_128);
        let mut storage = [Refill::EMPTY; 4];
        // SAFETY: Array covers the capacity for two configurations, SC exclusive ring.
        unsafe {
            let mut sc = SchedContext::new(storage.as_mut_ptr(), storage.len());
            sc.refills.configure(Tick::ZERO, Tick::from(10), Tick::from(100), 4, true, false);
            assert!(sc.refills.sporadic());
            assert_eq!(sc.refills.capacity(), 4);
            assert_eq!(sc.refills.length, 1);
            sc.refills.configure(Tick::ZERO, Tick::from(10), Tick::ZERO, 2, false, false);
            assert!(!sc.refills.sporadic());
            assert_eq!(sc.refills.capacity(), 2);
            assert_eq!(sc.refills.length, 2);
        }
    }

    #[test]
    fn split_full_ring_and_overrun_conserve_budget() {
        let mut storage = [Refill::EMPTY; 2];
        // SAFETY: The storage address remains stable throughout the test and is
        // exclusively owned by a SC.
        unsafe {
            let mut sc = SchedContext::new(storage.as_mut_ptr(), storage.len());
            sc.refills.configure(Tick::ZERO, Tick::from(10), Tick::from(100), 2, false, false);
            assert!(!sc.charge(Tick::from(3)));
            sc.refills.unblock(Tick::from(50));
            assert!(!sc.charge(Tick::from(3)));
            assert_eq!(sc.refills.budget(), Tick::from(10));
            assert_eq!(storage[sc.refills.head], Refill {
                ready: Tick::from(53),
                amount: Tick::from(4)
            });
            assert_eq!(storage[(sc.refills.head + 1) % 2], Refill {
                ready: Tick::from(147),
                amount: Tick::from(6)
            });
            assert!(sc.charge(Tick::from(18)));
            assert_eq!(sc.refills.budget(), Tick::from(10));
            assert_eq!(sc.consumed, Tick::from(24));
            assert!(!sc.refills.ready(Tick::from(100)));
            assert!(sc.refills.length <= 2);
        }
    }

    #[test]
    fn active_reconfigure_keeps_depleted_head_and_delays_added_bandwidth() {
        let mut storage = [Refill::EMPTY; 4];
        // SAFETY: Array covers the capacity for two configurations, SC exclusive ring.
        unsafe {
            let mut sc = SchedContext::new(storage.as_mut_ptr(), storage.len());
            sc.refills.configure(Tick::ZERO, Tick::from(10), Tick::from(100), 4, false, false);
            sc.charge(Tick::from(8));
            let ready = sc.refills.configure(
                Tick::from(8),
                Tick::from(20),
                Tick::from(200),
                2,
                false,
                true,
            );
            assert_eq!(ready, Tick::from(8));
            assert_eq!(sc.refills.budget(), Tick::from(20));
            assert_eq!(storage[0], Refill { ready: Tick::from(8), amount: Tick::from(2) });
            assert_eq!(storage[1], Refill { ready: Tick::from(208), amount: Tick::from(18) });
            sc.refills.surrender();
            assert_eq!(sc.consumed, Tick::from(8));
            assert!(!sc.refills.ready(Tick::from(207)));
            assert!(sc.refills.ready(Tick::from(208)));
        }
    }

    #[test]
    fn round_robin_tracks_usage_without_period_throttling() {
        let mut storage = [Refill::EMPTY; 2];
        // SAFETY: Same exclusive storage guarantees as for constructing SC.
        unsafe {
            let mut sc = SchedContext::new(storage.as_mut_ptr(), storage.len());
            sc.refills.configure(Tick::ZERO, Tick::from(10), Tick::ZERO, 2, false, false);
            assert!(!sc.charge(Tick::from(3)));
            assert_eq!(storage[0].amount, Tick::from(7));
            assert!(sc.charge(Tick::from(18)));
            assert_eq!(storage[0].amount, Tick::from(9));
            assert_eq!(sc.refills.budget(), Tick::from(10));
            sc.refills.surrender();
            assert_eq!(storage[0].amount, Tick::from(10));
            assert_eq!(sc.consumed, Tick::from(21));
        }
    }
}
