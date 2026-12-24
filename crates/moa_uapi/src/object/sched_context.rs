// SPDX-License-Identifier: Apache-2.0
//! Bind scheduling contexts and query CPU time.

use moa_types::repr_enum;

repr_enum! {
    /// Methods on a [`SchedContext`](crate::SchedContext).
    ///
    /// A scheduling context can bind to one thread and one notification independently.
    ///
    /// Pass the target in `x0` to [`Syscall::Call`](crate::Syscall::Call). The reply clears `x0`
    /// and carries an [`ErrorCode`](crate::ErrorCode) in the label. On success only the listed MRs
    /// are returned, with no capabilities. On failure the MRs carry error details.
    ///
    /// Unknown labels return `IllegalOperation`. A missing capability returns `TruncatedMessage`
    /// and a capability of the wrong type returns `InvalidCapability`.
    pub enum SchedContextOp: u64, start = 1, step = 1 {
        /// Binds to a thread or notification object.
        ///
        /// ```text
        /// pub fn sched_context_bind(sc: Cap<SchedContext>, obj: Cap<SchedBindable>) -> ErrorCode;
        /// ```
        ///
        /// Use `MessageInfo::with_caps(1, 1, 0)`. Attach `obj` at index 0. When binding to a
        /// TCB, neither party can already have a TCB–SC binding. When binding to a Notification,
        /// neither party can already have a Notification–SC binding. Repeated binding to the same
        /// object also returns `IllegalOperation`. When the target thread is blocked and the SC
        /// currently has insufficient available budget, it returns `IllegalOperation`. Binding SC
        /// does not clear the TCB's explicit suspend state and does not automatically complete
        /// pending IPC waits. A Notification can lend its SC to wake a thread without an SC.
        Bind,
        /// Dissociate the thread, notification object, and reply chain associations of the SC.
        ///
        /// `pub fn sched_context_unbind(sc: Cap<SchedContext>) -> ErrorCode;`
        ///
        /// Use `MessageInfo::new(2, 0)`. Succeeds when unbound. Returns `IllegalOperation` when SC
        /// currently belongs to the calling thread. The thread no longer owns the budget, but the
        /// TCB, Notification, or Reply objects are not deleted.
        Unbind,
        /// Only unbind from the specified object.
        ///
        /// ```text
        /// pub fn sched_context_unbind_object(sc: Cap<SchedContext>,
        ///     obj: Cap<SchedBindable>) -> ErrorCode;
        /// ```
        ///
        /// Use `MessageInfo::with_caps(3, 1, 0)`. Attach `obj` at index 0. The specified
        /// object must be actually bound to this SC. Bindings of other types remain unchanged.
        /// Object is not bound to this SC, or the specified TCB is the calling thread, returns
        /// `IllegalOperation`.
        UnbindObject,
        /// Read and deduct accumulated processor time.
        ///
        /// `pub fn sched_context_consumed(sc: Cap<SchedContext>) -> (ErrorCode, moa_time::TimeNs);`
        ///
        /// Use `MessageInfo::new(4, 0)`, successful reply sets MR0 to `consumed` in nanoseconds.
        /// Counting for SC, including threads that borrow it, does not represent wall-clock time
        /// elapsed or remaining budget. The kernel accounts for currently billed usage, converting
        /// the tick value down to nanoseconds and deducting the previously read counter. When the
        /// requested amount exceeds the range representable by a single return value, return a
        /// portion that can be represented and retain the remainder for subsequent reads. This
        /// neither replenishes the budget nor clears the refill queue.
        Consumed,
        /// Request scheduling SC's currently associated thread, and read the accumulated
        /// consumption of that SC.
        ///
        /// `pub fn sched_context_yield_to(sc: Cap<SchedContext>) -> (ErrorCode, moa_time::TimeNs);`
        ///
        /// Use `MessageInfo::new(5, 0)`, successful reply with MR0 returning `consumed` in
        /// nanosecond units. The SC must be associated with another thread, and that thread's
        /// priority must not exceed the caller's MCP. Otherwise, return `IllegalOperation`.
        /// Schedule the target to run if it is runnable, has available budget, and its priority is
        /// at least as high as the caller's. Otherwise, it may return immediately without
        /// guaranteeing the target has executed or providing budget to the target. The caller
        /// obtains delayed response only when it is rescheduled, with no fixed upper bound on the
        /// wait time. Read and deduction rules are the same as [`Consumed`](Self::Consumed), the
        /// return value may include previously unreads amounts, not just the increment during the
        /// current yield period.
        YieldTo,
    }
}
