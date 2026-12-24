//! Scheduling domain and cyclic scheduling table configuration.
//! All time parameters and results are specified in nanoseconds.

use moa_time::TimeNs;
pub use moa_uapi::DomainControl;
use moa_uapi::{Cap, DomainControlOp, IpcBuffer, MessageInfo, Tcb};

use super::error::{Result, decode_status};
use crate::ipc::{self, call1_1, call1_2, call3_2};

/// Move a thread into a specified scheduling domain.
///
/// # Errors
///
/// See [`DomainControlOp::Set`].
///
/// # Safety
///
/// During invocation, if `ctl` resolves to a non-empty slot, that slot must hold a `DomainControl`
/// capability. Initialize the caller's TLS and IPC buffer. The TLS pointer and kernel binding must
/// refer to the same buffer. Keep the buffer readable, writable and exclusively accessible
/// throughout the call. Avoid conflicting references and aliasing mappings. Capability operations
/// must not corrupt live Rust memory, references, or thread execution context.
#[inline]
pub unsafe fn domain_set(ctl: Cap<DomainControl>, tcb: Cap<Tcb>, domain: u64) -> Result<()> {
    // SAFETY: The caller owns the buffer exclusively. This borrow ends before the syscall.
    unsafe { IpcBuffer::from_ptr(ipc::ipc_buffer()).set_cap(0, tcb) };
    let info = MessageInfo::with_caps(DomainControlOp::Set.value(), 1, 1);
    // SAFETY: The caller guarantees valid capabilities and a bound IPC buffer.
    let (_, info, mr0) = unsafe { call1_1(ctl.erase(), info, domain) };
    decode_status!(info, mr0)
}

/// Modify an entry in the loop scheduling table.
///
/// # Errors
///
/// See [`DomainControlOp::ScheduleConfigure`].
///
/// # Safety
///
/// `ctl` must point to a valid `DomainControl` capability. Context switching must not corrupt
/// thread execution context.
#[inline]
pub unsafe fn domain_schedule_configure(
    ctl: Cap<DomainControl>,
    index: u64,
    domain: u64,
    duration: TimeNs,
) -> Result<()> {
    let info = MessageInfo::new(DomainControlOp::ScheduleConfigure.value(), 3);
    // SAFETY: The caller guarantees that the target supports this ABI operation.
    let (_, info, mr0, mr1) =
        unsafe { call3_2(ctl.erase(), info, index, domain, duration.value()) };
    decode_status!(info, mr0, mr1)
}

/// Select the starting item and immediately terminate the current domain window.
///
/// # Errors
///
/// See [`DomainControlOp::ScheduleSetStart`].
///
/// # Safety
///
/// Same as [`domain_schedule_configure`].
#[inline]
pub unsafe fn domain_schedule_set_start(ctl: Cap<DomainControl>, index: u64) -> Result<()> {
    let info = MessageInfo::new(DomainControlOp::ScheduleSetStart.value(), 1);
    // SAFETY: The caller guarantees that the target supports this ABI operation.
    let (_, info, mr0, mr1) = unsafe { call1_2(ctl.erase(), info, index) };
    decode_status!(info, mr0, mr1)
}
