// SPDX-License-Identifier: Apache-2.0
//! Configuration of scheduling budget.

use moa_bitflags::bitflags;
use moa_types::repr_enum;

bitflags! {
    /// Scheduling context configuration flags. Unknown bits are ignored by the kernel.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
    pub struct SchedContextFlags: u64 {
        /// Apply sporadic server refill rules when set. Otherwise use the
        /// default non-sporadic rules.
        const SPORADIC = 1;
    }
}

repr_enum! {
    /// Methods on a [`SchedControl`](crate::SchedControl) capability.
    ///
    /// The control capability determines the configurable processor, without allowing selection of
    /// other cores via parameters. Pass the target capability in `x0` to
    /// [`Syscall::Call`](crate::Syscall::Call). The reply label carries an
    /// [`ErrorCode`](crate::ErrorCode). On success, `x0` is zero and the reply contains no message
    /// words or capabilities. Unknown labels return `IllegalOperation`. Missing arguments return
    /// `TruncatedMessage`.
    pub enum SchedControlOp: u64 {
        /// Configure the scheduling context's budget, period, refill
        /// capacity and timeout identifier.
        ///
        /// ```text
        /// pub fn sched_control_configure(ctl: Cap<SchedControl>, sc: Cap<SchedContext>,
        ///     budget: moa_time::TimeNs, period: moa_time::TimeNs, extra_refills: u64,
        ///     badge: Badge, flags: SchedContextFlags) -> ErrorCode;
        /// ```
        ///
        /// Use `MessageInfo::with_caps(1, 1, 5)`. Attach `sc` at index 0. Pass `budget`, `period`,
        /// `extra_refills`, `badge` and `flags` in MR0–MR4. MR4 occupies `msg[4]`
        /// in the caller's IPC buffer.
        ///
        /// Specify both times in nanoseconds with `0 < budget <= period`. The kernel rounds the
        /// budget down and the period up to whole ticks so conversion cannot increase the requested
        /// share of CPU time. The result must fit the platform's range and meet its minimum budget.
        ///
        /// Equal values select round-robin scheduling. The rounded-down budget becomes the time
        /// slice, with no periodic throttling. Two refill records are reserved. The remaining
        /// capacity limits `extra_refills`. The timeout fault uses `badge` to identify this context
        /// without changing any capability badge.
        ///
        /// New and inactive contexts receive an initial budget. Active contexts retain bandwidth
        /// constraints and may have to wait for a refill. Configuration neither binds a context nor
        /// resumes a thread. Queue updates and rescheduling depend on the current state.
        ///
        /// A capability of the wrong type returns `InvalidCapability`. Invalid times or refill
        /// counts return `RangeError`. Time bounds in error replies use nanoseconds.
        Configure = 1,
    }
}
