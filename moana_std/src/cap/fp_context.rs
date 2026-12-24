//! Binding of thread FP/SIMD context and register read/write.

use moa_uapi::{Cap, FpContextOp, IpcBuffer, MessageInfo, Tcb};
pub use moa_uapi::{FpContext, UserFpContext};

use super::error::{Result, decode_status};
use crate::ipc::{self, call0_0, call0_1};

/// Bind FP/SIMD context to a thread.
///
/// # Errors
///
/// Return an object operation error if either side already has a binding.
///
/// # Safety
///
/// The calling thread must exclusively hold a valid IPC buffer, and must have previously finished
/// its Rust borrow of it. The caller must ensure that the target thread can access the register
/// contents saved in the context.
#[inline]
pub unsafe fn fp_context_bind(fp: Cap<FpContext>, tcb: Cap<Tcb>) -> Result<()> {
    // SAFETY: Caller owns the IPC buffer exclusively. Cap0 carries the target TCB.
    unsafe { IpcBuffer::from_ptr(ipc::ipc_buffer()).set_cap(0, tcb) };
    let info = MessageInfo::with_caps(FpContextOp::Bind.value(), 1, 0);
    // SAFETY: The caller guarantees that the target thread can receive this register context.
    let (_, info, mr0) = unsafe { call0_1(fp.erase(), info) };
    decode_status!(info, mr0)
}

/// Unbind and save FP/SIMD context for reuse on next bind.
///
/// # Errors
///
/// Returns an object operation error when context is not bound.
///
/// # Safety
///
/// The caller must coordinate the target thread's use of FP/SIMD. Execution recovery depends on
/// re-binding the original context before restoring the original register state.
#[inline]
pub unsafe fn fp_context_unbind(fp: Cap<FpContext>) -> Result<()> {
    let info = MessageInfo::new(FpContextOp::Unbind.value(), 0);
    // SAFETY: The caller is responsible for the target thread's register context.
    let (_, info) = unsafe { call0_0(fp.erase(), info) };
    decode_status!(info)
}

/// Read the specified range of the target context into the IPC buffer at
/// `msg[start..start + count]`, returning `count` on success.
///
/// Index refers to [`UserFpContext`], and request format refers to [`FpContextOp::ReadRegisters`].
///
/// # Errors
///
/// Returns an error if the range is invalid or if a writable IPC buffer is missing.
/// # Safety
///
/// The current thread must exclusively hold an initialized and kernel-writable IPC buffer. A borrow
/// of it must be dropped prior to the call.
#[inline]
pub unsafe fn fp_context_read_registers(fp: Cap<FpContext>, start: u64, count: u64) -> Result<u64> {
    let info = MessageInfo::new(FpContextOp::ReadRegisters.value(), 2);
    // SAFETY: The caller guarantees that the target capability is valid, and the kernel may write
    // to the caller's thread's buffer.
    let (_, info, mr0) = unsafe { ipc::call2_1(fp.erase(), info, start, count) };
    decode_status!(info, mr0 => Ok(count))
}

/// Write the IPC buffer's `msg[start..start + count]` into the corresponding
/// range of the target context.
///
/// Index refers to [`UserFpContext`], and request format is specified in
/// [`FpContextOp::WriteRegisters`].
///
/// # Errors
///
/// Returns an error if the range is invalid or if a readable IPC buffer is missing.
/// # Safety
///
/// The caller must ensure the written register values are suitable for restoring and executing the
/// target thread.
/// The current thread must exclusively hold an initialized and kernel-readable IPC buffer. A borrow
/// of it must be dropped prior to the call.
#[inline]
pub unsafe fn fp_context_write_registers(fp: Cap<FpContext>, start: u64, count: u64) -> Result<()> {
    let info = MessageInfo::new(FpContextOp::WriteRegisters.value(), 2);
    // SAFETY: The caller guarantees that the input data is valid and accessible to the kernel for
    // reading from the caller's thread's buffer.
    let (_, info, mr0) = unsafe { ipc::call2_1(fp.erase(), info, start, count) };
    decode_status!(info, mr0)
}
