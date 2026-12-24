//! Allocation of address space identifiers.

pub use moa_uapi::AsidPool;
use moa_uapi::{AsidPoolOp, Cap, IpcBuffer, MessageInfo, VSpace};

use super::error::{Result, decode_status};
use crate::ipc::{self, call0_4};

/// Allocate a non-zero ASID to an unregistered `VSpace`.
///
/// # Errors
///
/// See [`AsidPoolOp::Assign`].
///
/// # Safety
///
/// Initialize the caller's TLS and IPC buffer. The TLS pointer and kernel binding must refer to the
/// same buffer. Keep the buffer readable, writable and exclusively accessible throughout the call.
/// Avoid conflicting references and aliasing mappings. Capability operations must not corrupt live
/// Rust memory, references, or thread execution context.
#[inline]
pub unsafe fn asid_pool_assign(pool: Cap<AsidPool>, vspace: Cap<VSpace>) -> Result<()> {
    // SAFETY: The caller owns the buffer exclusively. This borrow ends before the syscall.
    unsafe { IpcBuffer::from_ptr(ipc::ipc_buffer()).set_cap(0, vspace) };
    let info = MessageInfo::with_caps(AsidPoolOp::Assign.value(), 1, 0);
    // SAFETY: The caller guarantees valid capabilities and a bound IPC buffer.
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { call0_4(pool.erase(), info) };
    // SAFETY: The buffer remains valid and exclusive while error decoding reads MR4.
    unsafe { decode_status!(info, mr0, mr1, mr2, mr3) }
}
