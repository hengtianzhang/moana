//! Scheduling operations for the current thread.

use moa_uapi::Syscall;

use crate::sys::syscall;

/// Yield the remaining budget of the current refill.
///
/// Execution resumes only after another budget refill. See [`moa_uapi::Syscall::YieldBudget`].
/// No TLS or IPC buffer required, no parameters or return values.
#[inline(always)]
pub fn yield_budget() {
    syscall!(Syscall::YieldBudget.value(), [], [], [] => ());
}
