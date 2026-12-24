//! Notification send and receive operations without relying on IPC buffers.

pub use moa_uapi::Notification;
use moa_uapi::{Badge, Cap, Syscall};

use crate::sys::syscall;

/// Send notification without accessing IPC buffer.
///
/// # Safety
///
/// Dest must indeed point to a notification capability. The caller must maintain the runtime
/// invariants associated with capability operations.
#[inline(always)]
pub unsafe fn signal(dest: Cap<Notification>) {
    // When notifying a capability, the kernel only reads x0.
    syscall!(Syscall::Send.value(), ["x0" => dest.value()], [], [] => ());
}

/// Wait for notification and return the accumulated badge without accessing the IPC buffer.
///
/// # Safety
///
/// Src must indeed point to a notification capability. The caller must maintain runtime invariants
/// associated with capability operations.
#[inline(always)]
pub unsafe fn wait(src: Cap<Notification>) -> Badge {
    // On receiving a notification, the kernel only writes back x0.
    syscall!(Syscall::Recv.value(), ["x0" => src.value()], ["x0" => badge], [] => Badge::from(badge))
}

/// Attempt to fetch a notification. The meaning of zero is determined by the application's badge
/// policy, with no access to the IPC buffer.
///
/// # Safety
///
/// Same as [`wait`].
#[inline(always)]
pub unsafe fn try_wait(src: Cap<Notification>) -> Badge {
    // On receiving a notification, the kernel only writes back x0.
    syscall!(
        Syscall::TryRecv.value(),
        ["x0" => src.value()],
        ["x0" => badge],
        [] => Badge::from(badge)
    )
}
