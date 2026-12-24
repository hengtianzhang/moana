//! Bind scheduling contexts, read their usage, and yield.
//! All time parameters and results are specified in nanoseconds.

use moa_time::TimeNs;
use moa_uapi::{Cap, IpcBuffer, MessageInfo, SchedContextOp};
pub use moa_uapi::{SchedBindable, SchedContext};

use super::error::{Result, decode_status};
use crate::ipc::{self, call0_0, call0_1};

/// Binds to a thread or notification object.
///
/// # Errors
///
/// See [`SchedContextOp::Bind`].
///
/// # Safety
///
/// During invocation, if `sc` resolves to a non-empty slot, that slot must hold the `SchedContext`
/// capability. Initialize the caller's TLS and IPC buffer. The TLS pointer and kernel binding must
/// refer to the same buffer. Keep the buffer readable, writable and exclusively accessible
/// throughout the call. Avoid conflicting references and aliasing mappings. Capability operations
/// must not corrupt live Rust memory, references, or thread execution context.
#[inline]
pub unsafe fn sched_context_bind(sc: Cap<SchedContext>, obj: Cap<SchedBindable>) -> Result<()> {
    // SAFETY: The caller owns the buffer exclusively. This borrow ends before the syscall.
    unsafe { IpcBuffer::from_ptr(ipc::ipc_buffer()).set_cap(0, obj) };
    let info = MessageInfo::with_caps(SchedContextOp::Bind.value(), 1, 0);
    // SAFETY: The caller guarantees valid capabilities and a bound IPC buffer.
    let (_, info, mr0) = unsafe { call0_1(sc.erase(), info) };
    decode_status!(info, mr0)
}

/// Dissociate the thread, notification object, and reply chain associations of the SC.
///
/// # Errors
///
/// See [`SchedContextOp::Unbind`].
///
/// # Safety
///
/// `sc` must point to a valid `SchedContext` capability. The caller must ensure that the execution
/// and scheduling state of the associated thread remains valid after unbinding.
#[inline]
pub unsafe fn sched_context_unbind(sc: Cap<SchedContext>) -> Result<()> {
    let info = MessageInfo::new(SchedContextOp::Unbind.value(), 0);
    // SAFETY: The caller guarantees that the target supports this ABI operation.
    let (_, info) = unsafe { call0_0(sc.erase(), info) };
    decode_status!(info)
}

/// Only unbind from the specified object.
///
/// # Errors
///
/// See [`SchedContextOp::UnbindObject`].
///
/// # Safety
///
/// Same as [`sched_context_bind`].
#[inline]
pub unsafe fn sched_context_unbind_object(
    sc: Cap<SchedContext>,
    obj: Cap<SchedBindable>,
) -> Result<()> {
    // SAFETY: The caller owns the buffer exclusively. This borrow ends before the syscall.
    unsafe { IpcBuffer::from_ptr(ipc::ipc_buffer()).set_cap(0, obj) };
    let info = MessageInfo::with_caps(SchedContextOp::UnbindObject.value(), 1, 0);
    // SAFETY: The caller guarantees valid capabilities and a bound IPC buffer.
    let (_, info, mr0) = unsafe { call0_1(sc.erase(), info) };
    decode_status!(info, mr0)
}

/// Read and deduct the processor time consumed by the scheduling context, returning
/// the value in nanoseconds.
///
/// # Errors
///
/// See [`SchedContextOp::Consumed`].
///
/// # Safety
///
/// `sc` must point to a valid `SchedContext` capability.
#[inline]
pub unsafe fn sched_context_consumed(sc: Cap<SchedContext>) -> Result<TimeNs> {
    let info = MessageInfo::new(SchedContextOp::Consumed.value(), 0);
    // SAFETY: The caller guarantees that the target supports this ABI operation.
    let (_, info, mr0) = unsafe { call0_1(sc.erase(), info) };
    decode_status!(info => Ok(TimeNs::from(mr0)))
}

/// Request scheduling of a thread associated with a specified context, returning the processor time
/// consumed by that context, in nanoseconds.
///
/// # Errors
///
/// See [`SchedContextOp::YieldTo`].
///
/// # Safety
///
/// `sc` must point to a valid `SchedContext` capability. The caller must maintain the thread
/// execution context.
#[inline]
pub unsafe fn sched_context_yield_to(sc: Cap<SchedContext>) -> Result<TimeNs> {
    let info = MessageInfo::new(SchedContextOp::YieldTo.value(), 0);
    // SAFETY: The caller guarantees that the target supports this ABI operation.
    let (_, info, mr0) = unsafe { call0_1(sc.erase(), info) };
    decode_status!(info => Ok(TimeNs::from(mr0)))
}
