//! Configuration of scheduling budget.
//! All time parameters and results are specified in nanoseconds.

use moa_time::TimeNs;
use moa_uapi::{Badge, Cap, IpcBuffer, MessageInfo, SchedContext, SchedControlOp};
pub use moa_uapi::{SchedContextFlags, SchedControl};

use super::error::{Result, decode_status};
use crate::ipc::{self, call4_2};

/// Scheduling context budget configuration, all times expressed in nanoseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SchedParams {
    /// Per-cycle budget.
    pub budget: TimeNs,
    /// Refill period.
    pub period: TimeNs,
    /// Number of enabled refill records beyond the two base entries. The total cannot exceed the
    /// capacity allocated at creation.
    pub extra_refills: u64,
    /// Indication of timeout failure.
    pub badge: Badge,
    /// Scheduling flag.
    pub flags: SchedContextFlags,
}

/// Configure the scheduling context's budget, period, refill capacity and timeout identifier.
///
/// # Errors
///
/// See [`SchedControlOp::Configure`].
///
/// # Safety
///
/// During invocation, if `ctl` resolves to a non-empty slot, that slot must hold the `SchedControl`
/// capability. Initialize the caller's TLS and IPC buffer. The TLS pointer and kernel binding must
/// refer to the same buffer. Keep the buffer readable, writable and exclusively accessible
/// throughout the call. Avoid conflicting references and aliasing mappings. Capability operations
/// must not corrupt live Rust memory, references, or thread execution context.
#[inline]
pub unsafe fn sched_control_configure(
    ctl: Cap<SchedControl>,
    sc: Cap<SchedContext>,
    params: &SchedParams,
) -> Result<()> {
    // SAFETY: The caller owns the buffer exclusively. This borrow ends before the syscall.
    unsafe {
        let buffer = IpcBuffer::from_ptr(ipc::ipc_buffer());
        buffer.set_mr(4, params.flags.value());
        buffer.set_cap(0, sc);
    }
    let info = MessageInfo::with_caps(SchedControlOp::Configure.value(), 1, 5);
    // SAFETY: The caller guarantees valid capabilities and a bound IPC buffer.
    let (_, info, mr0, mr1) = unsafe {
        call4_2(
            ctl.erase(),
            info,
            params.budget.value(),
            params.period.value(),
            params.extra_refills,
            params.badge.value(),
        )
    };
    decode_status!(info, mr0, mr1)
}
