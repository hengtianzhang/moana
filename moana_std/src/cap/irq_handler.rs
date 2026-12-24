//! Binding, acknowledgment, and unbinding of interrupt notifications.

pub use moa_uapi::IrqHandler;
use moa_uapi::{Cap, IpcBuffer, IrqHandlerOp, MessageInfo, Notification};

use super::error::{Result, decode_status};
use crate::ipc::{self, call0_0, call0_1};

/// Set up Notification to send a signal when an interrupt arrives.
///
/// # Errors
///
/// See [`IrqHandlerOp::SetNotification`].
///
/// # Safety
///
/// During invocation, if `handler` resolves to a non-empty slot, that slot must hold the
/// `IrqHandler` capability. Initialize the caller's TLS and IPC buffer. The TLS pointer and kernel
/// binding must refer to the same buffer. Keep the buffer readable, writable and exclusively
/// accessible throughout the call. Avoid conflicting references and aliasing mappings. The caller
/// must also maintain synchronization required for device protocols and interrupt handling.
/// Capability operations must not corrupt live Rust memory, references, or
/// thread execution context.
#[inline]
pub unsafe fn irq_handler_set_notification(
    handler: Cap<IrqHandler>,
    ntfn: Cap<Notification>,
) -> Result<()> {
    // SAFETY: The caller owns the buffer exclusively. This borrow ends before the syscall.
    unsafe { IpcBuffer::from_ptr(ipc::ipc_buffer()).set_cap(0, ntfn) };
    let info = MessageInfo::with_caps(IrqHandlerOp::SetNotification.value(), 1, 0);
    // SAFETY: The caller guarantees valid capabilities and a bound IPC buffer.
    let (_, info, mr0) = unsafe { call0_1(handler.erase(), info) };
    decode_status!(info, mr0)
}

/// Complete interrupt handling to allow subsequent interrupts to be delivered again.
///
/// # Errors
///
/// See [`IrqHandlerOp::Ack`].
///
/// # Safety
///
/// `handler` must point to a valid `IrqHandler` capability. The caller must maintain
/// synchronization and runtime invariants required by device protocols and interrupt handling.
#[inline]
pub unsafe fn irq_handler_ack(handler: Cap<IrqHandler>) -> Result<()> {
    let info = MessageInfo::new(IrqHandlerOp::Ack.value(), 0);
    // SAFETY: The caller guarantees that the target supports this ABI operation.
    let (_, info) = unsafe { call0_0(handler.erase(), info) };
    decode_status!(info)
}

/// Unbind the notification object.
///
/// # Errors
///
/// See [`IrqHandlerOp::Clear`].
///
/// # Safety
///
/// Same as [`irq_handler_ack`].
#[inline]
pub unsafe fn irq_handler_clear(handler: Cap<IrqHandler>) -> Result<()> {
    let info = MessageInfo::new(IrqHandlerOp::Clear.value(), 0);
    // SAFETY: The caller guarantees that the target supports this ABI operation.
    let (_, info) = unsafe { call0_0(handler.erase(), info) };
    decode_status!(info)
}
