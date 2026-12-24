//! ASID pool configuration.

pub use moa_uapi::AsidControl;
use moa_uapi::{AsidControlOp, AsidPool, Cap, IpcBuffer, MessageInfo};

use super::error::{Result, decode_status};
use crate::ipc::{call0_1, ipc_buffer};

/// Allocate an ASID range for an ASID pool created via `Retype`.
///
/// # Errors
///
/// See [`AsidControlOp::ConfigurePool`].
///
/// # Safety
///
/// Initialize the caller's TLS and IPC buffer. The TLS pointer and kernel binding must refer to the
/// same buffer. Keep the buffer readable, writable and exclusively accessible throughout the call.
/// Avoid conflicting references and aliasing mappings. Capability operations must not corrupt live
/// Rust memory, references, or thread execution context.
#[inline]
pub unsafe fn asid_control_configure_pool(
    ctl: Cap<AsidControl>,
    pool: Cap<AsidPool>,
) -> Result<()> {
    // SAFETY: IPC buffer is exclusively owned by the caller and the borrow ends before
    // entering the system call.
    unsafe { IpcBuffer::from_ptr(ipc_buffer()).set_cap(0, pool) };
    let info = MessageInfo::with_caps(AsidControlOp::ConfigurePool.value(), 1, 0);
    // SAFETY: The caller guarantees valid capabilities and a bound IPC buffer.
    let (_, info, mr0) = unsafe { call0_1(ctl.erase(), info) };
    decode_status!(info, mr0)
}
