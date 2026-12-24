//! Configuration of interrupt handling and interprocessor interrupt sending capability.

use moa_uapi::{Cap, IpcBuffer, IpiSignal, IrqHandler, MessageInfo};
pub use moa_uapi::{IpiNumber, IrqControl, IrqControlOp};

use super::error::{Error, Result, decode_status};
use crate::ipc::{call1_2, call4_2, ipc_buffer};

/// To claim a regular interrupt or an LPI routed to this core via a `Retype`-created handler.
///
/// # Errors
///
/// See [`IrqControlOp::ConfigureHandler`].
///
/// # Safety
///
/// Initialize the caller's TLS and IPC buffer. The TLS pointer and kernel binding must refer to the
/// same buffer. Keep the buffer readable, writable and exclusively accessible throughout the call.
/// Avoid conflicting references and aliasing mappings. The caller must also maintain
/// synchronization required for device protocols and interrupt handling. Capability operations must
/// not corrupt live Rust memory, references, or thread execution context.
#[inline]
pub unsafe fn irq_control_configure_handler(
    ctl: Cap<IrqControl>,
    handler: Cap<IrqHandler>,
    irq: u64,
) -> Result<()> {
    // SAFETY: The caller owns the buffer exclusively. This borrow ends before the syscall.
    unsafe { IpcBuffer::from_ptr(ipc_buffer()).set_cap(0, handler) };
    let info = MessageInfo::with_caps(IrqControlOp::ConfigureHandler.value(), 1, 1);
    // SAFETY: The caller guarantees valid capabilities and a bound IPC buffer.
    let (_, info, mr0, mr1) = unsafe { call1_2(ctl.erase(), info, irq) };
    decode_status!(info, mr0, mr1)
}

/// Set up a number and logical CPU mask for an `IpiSignal` created via `Retype`.
///
/// Request parameters, permissions, and behaviors are as specified in
/// [`IrqControlOp::ConfigureIpiSignal`].
///
/// # Errors
///
/// Return `TruncatedMessage` when the mask slice is empty, return `InvalidArgument` when the
/// message cannot be packed into an IPC message.
/// Kernel validates the target set. Returns a capability error with details on failure.
///
/// # Safety
///
/// When the mask is valid, the caller must adhere to the buffer requirements specified by
/// [`irq_control_configure_handler`].
/// Mask slicing must not overlap with the physical memory of the IPC buffer.
#[inline]
pub unsafe fn irq_control_configure_ipi_signal(
    ctl: Cap<IrqControl>,
    signal: Cap<IpiSignal>,
    number: IpiNumber,
    cpumask: &[u64],
) -> Result<()> {
    if cpumask.is_empty() {
        return Err(Error::TruncatedMessage);
    }
    let nr_mrs = 1 + cpumask.len() as u64;
    if nr_mrs > MessageInfo::MAX_MRS {
        return Err(Error::InvalidArgument { index: 1 });
    }
    let (head, tail) = cpumask.split_at(cpumask.len().min(3));
    let mut mask = [0; 3];
    mask[..head.len()].copy_from_slice(head);
    // SAFETY: The caller owns the buffer exclusively. This borrow ends before the syscall.
    unsafe {
        let buffer = IpcBuffer::from_ptr(ipc_buffer());
        buffer.set_cap(0, signal);
        buffer.msg[4..4 + tail.len()].copy_from_slice(tail);
    }
    let info = MessageInfo::with_caps(IrqControlOp::ConfigureIpiSignal.value(), 1, nr_mrs);
    // SAFETY: The caller guarantees valid capabilities and a bound IPC buffer.
    let (_, info, mr0, mr1) =
        unsafe { call4_2(ctl.erase(), info, number.value(), mask[0], mask[1], mask[2]) };
    decode_status!(info, mr0, mr1)
}
