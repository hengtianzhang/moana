// SPDX-License-Identifier: Apache-2.0
//! Scheduling domain timer and window rotation.

use moa_time::Tick;

use crate::kernel::KernelState;

#[derive(Clone, Copy, Debug)]
pub(crate) struct DomainEntry {
    pub(crate) domain: u8,
    pub(crate) duration: Tick,
}

impl DomainEntry {
    pub(crate) const EMPTY: Self = Self { domain: 0, duration: Tick::ZERO };
}

/// Domain rotation schedule and active window.
#[derive(Debug)]
pub(crate) struct DomainSchedule {
    /// Domain running in the current window.
    pub(crate) current: u8,
    /// Absolute end tick of the current window.
    pub(crate) deadline: Tick,
    pub(crate) entries: &'static mut [DomainEntry],
    /// Schedule index to resume at when the table wraps.
    pub(crate) start: usize,
    /// Index of the active window.
    pub(crate) index: usize,
}

impl DomainSchedule {
    pub(super) const fn new() -> Self {
        Self { current: 0, deadline: Tick::MAX, entries: &mut [], start: 0, index: 0 }
    }

    pub(crate) const fn init_entries(&mut self, entries: &'static mut [DomainEntry]) {
        entries[0] = DomainEntry { domain: 0, duration: Tick::MAX };
        self.entries = entries;
    }
}

impl KernelState {
    pub(crate) const fn switch_domain(&mut self, index: usize, domain: u8, duration: Tick) {
        self.sched.domains.current = domain;
        self.sched.domains.index = index;
        self.sched.domains.deadline = self.sched.accounted_at.saturating_add(duration);
        self.sched.reschedule = true;
    }

    pub(super) const fn advance_domain(&mut self) {
        let next = self.sched.domains.index + 1;
        let index = if next >= self.sched.domains.entries.len()
            || self.sched.domains.entries[next].duration.value() == 0
        {
            self.sched.domains.start
        } else {
            next
        };
        let entry = &self.sched.domains.entries[index];
        self.switch_domain(index, entry.domain, entry.duration);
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

    use super::DomainEntry;
    use crate::kernel::KernelState;
    use crate::object::{Refill, SchedContext, Tcb};

    #[test]
    fn domain_windows_keep_independent_ready_queues() {
        let mut first = Tcb::new();
        let mut second = Tcb::new();
        second.domain = 1;
        let mut first_refills = [Refill::EMPTY; 2];
        let mut second_refills = [Refill::EMPTY; 2];
        let mut kernel = KernelState::test_storage();
        // SAFETY: Two-domain threads and independent SC are valid during testing.
        unsafe {
            let mut first_sc = SchedContext::new(first_refills.as_mut_ptr(), 2);
            let mut second_sc = SchedContext::new(second_refills.as_mut_ptr(), 2);
            first_sc.refills.configure(Tick::ZERO, Tick::from(100), Tick::ZERO, 2, false, false);
            second_sc.refills.configure(Tick::ZERO, Tick::from(100), Tick::ZERO, 2, false, false);
            kernel.bind_sc(ptr::null_mut(), &raw mut first_sc, &raw mut first);
            kernel.bind_sc(ptr::null_mut(), &raw mut second_sc, &raw mut second);
            kernel.sched.domains.entries[0] = DomainEntry { domain: 0, duration: Tick::from(10) };
            kernel.sched.domains.entries[1] = DomainEntry { domain: 1, duration: Tick::from(20) };
            kernel.switch_domain(0, 0, Tick::from(10));
            kernel.make_ready(&raw mut first);
            kernel.make_ready(&raw mut second);
            assert_eq!(kernel.sched.ready.domains[0].queues[0].head, &raw mut first);
            assert_eq!(kernel.sched.ready.domains[1].queues[0].head, &raw mut second);
            assert_eq!(
                kernel.finish_schedule::<TestBoard>(ptr::null_mut(), Tick::ZERO),
                (&raw mut first, Tick::from(10))
            );
            assert_eq!(
                kernel.finish_schedule::<TestBoard>(&raw mut first, Tick::from(10)),
                (&raw mut second, Tick::from(30))
            );
            assert_eq!(
                kernel.finish_schedule::<TestBoard>(&raw mut second, Tick::from(30)),
                (&raw mut first, Tick::from(40))
            );
            assert_eq!(first_sc.consumed, Tick::from(10));
            assert_eq!(second_sc.consumed, Tick::from(20));
        }
    }
}
