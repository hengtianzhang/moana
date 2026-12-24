//! Interprocessor interrupt transmission.

pub use moa_uapi::IpiSignal;
use moa_uapi::{Cap, Syscall};

use crate::sys::syscall;

/// Send interprocessor interrupt, without accessing IPC buffer.
///
/// # Safety
///
/// `dest` must point to the IPI send capability. Prior to the target core going offline,
/// applications must coordinate all senders to halt delivery.
#[inline(always)]
pub unsafe fn ipi_signal(dest: Cap<IpiSignal>) {
    // When sending IPI with capability, the kernel only reads x0.
    syscall!(Syscall::Send.value(), ["x0" => dest.value()], [], [] => ());
}
