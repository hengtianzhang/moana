// SPDX-License-Identifier: Apache-2.0
//! Scheduling domains and the cyclic schedule.

use moa_types::repr_enum;

repr_enum! {
    /// Methods on a [`DomainControl`](crate::DomainControl) capability.
    ///
    /// Pass the target capability in `x0` to [`Syscall::Call`](crate::Syscall::Call). The reply
    /// label carries an [`ErrorCode`](crate::ErrorCode). On success, `x0` is zero and the reply
    /// contains no message words or capabilities. This core's boot configuration specifies the
    /// [domain count](crate::RootBootInfo::domain_count). The domain participates in scheduling
    /// only within its own time window. Unknown labels return `IllegalOperation`. Missing arguments
    /// return `TruncatedMessage`.
    pub enum DomainControlOp: u64, start = 1, step = 1 {
        /// Move a thread into a specified scheduling domain.
        ///
        /// `pub fn domain_set(ctl: Cap<DomainControl>, tcb: Cap<Tcb>, domain: u64) -> ErrorCode;`
        ///
        /// Use `MessageInfo::with_caps(1, 1, 1)`. Pass `domain` in MR0 and attach `tcb` at index 0.
        /// The kernel checks the full word before narrowing it. A domain outside the configured
        /// range or a capability of the wrong type returns `InvalidArgument` at index 0.
        ///
        /// The scheduler updates the ready queues. A thread moved out of the active domain must
        /// wait for its new domain's window.
        Set,
        /// Update a window in the cyclic schedule.
        ///
        /// ```text
        /// pub fn domain_schedule_configure(ctl: Cap<DomainControl>, index: u64, domain: u64,
        ///     duration: moa_time::TimeNs) -> ErrorCode;
        /// ```
        ///
        /// Use `MessageInfo::new(2, 3)`. Pass `index`, `domain` and `duration` in MR0–MR2. The
        /// table has one slot per configured domain. Both indices start at zero. An out-of-range
        /// index or domain returns `RangeError`.
        ///
        /// The kernel rounds a positive duration in nanoseconds up to whole ticks so the window
        /// lasts at least as long as requested. The change takes effect the next time the scheduler
        /// reads the entry. It leaves the current deadline unchanged.
        ///
        /// Use `(domain, duration) = (0, 0)` to mark the end of the schedule. A zero duration for
        /// another domain or for the start entry returns `InvalidArgument` at index 2, as does a
        /// duration that cannot be represented in ticks.
        ScheduleConfigure,
        /// Select the starting item and immediately terminate the current domain window.
        ///
        /// `pub fn domain_schedule_set_start(ctl: Cap<DomainControl>, index: u64) -> ErrorCode;`
        ///
        /// Use `MessageInfo::new(3, 1)` and pass `index` in MR0. An out-of-range index returns
        /// `RangeError`. Selecting an end marker returns `InvalidArgument`.
        ///
        /// Switch to the selected window immediately and request rescheduling. The schedule loops
        /// back to this entry at the end marker or table boundary. If the caller loses the CPU, its
        /// next opportunity to run depends on the schedule and its remaining budget.
        ScheduleSetStart,
    }
}
