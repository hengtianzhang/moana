//! Pointer to the current thread's IPC buffer, without allocating or wrapping a buffer.

use core::cell::Cell;
use core::ptr;

pub use moa_uapi::IpcBuffer;

#[thread_local]
static IPC_BUFFER: Cell<*mut IpcBuffer> = Cell::new(ptr::null_mut());

/// Returns the user address of the IPC buffer stored in TLS. Null if not set. Borrow and assemble a
/// message via [`IpcBuffer::from_ptr`]. The borrow must be dropped prior to the call.
#[inline(always)]
pub fn ipc_buffer() -> *mut IpcBuffer {
    IPC_BUFFER.get()
}

/// Set the IPC buffer pointer saved for the current thread, without allocating, zeroing, or
/// modifying the kernel TCB.
/// The caller modifies only its own TLS, and cannot set a pointer for another thread.
///
/// # Safety
///
/// On call, TLS must be initialized. When a non-null pointer is used for buffer access or
/// capability call, it must satisfy the conditions of [`IpcBuffer::from_ptr`], and must be bound to
/// the thread's kernel buffer.
#[inline(always)]
pub unsafe fn set_ipc_buffer(buffer: *mut IpcBuffer) {
    IPC_BUFFER.set(buffer);
}
