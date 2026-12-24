//! Thread configuration, scheduling, and register access through a thread control block (TCB).
//!
//! MR0–MR3 travel in registers. The IPC buffer carries the remaining arguments and attached
//! capabilities.
//! Each operation defines the layout of its successful result.

use moa_uapi::{
    CNode, Cap, CapData, Endpoint, Frame, IpcBuffer, MessageInfo, Notification, TcbOp, VSpace,
};
pub use moa_uapi::{
    CopyRegistersFlags, Priority, ReadRegistersFlags, Tcb, UserContext, WriteRegistersFlags,
};

use super::error::{Result, decode_status};
use crate::ipc::{self, call0_0, call0_1, call1_1, call1_2, call4_1};

/// Execution environment and entry parameters for a suspended thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TcbConfig {
    /// The `CNode` at the root of the capability space.
    pub cnode: Cap<CNode>,
    /// Guard data of the root capability. Zero indicates the guard from the source capability.
    pub cnode_data: CapData,
    /// Root `VSpace` with assigned ASID.
    pub vspace: Cap<VSpace>,
    /// Virtual address of the IPC buffer for the target thread. Zero indicates disabled.
    pub ipc_buffer: u64,
    /// Frame backing the IPC buffer.
    pub buffer_frame: Cap<Frame>,
    /// Initial stack pointer.
    pub sp: u64,
    /// Entry instruction address.
    pub pc: u64,
    /// Entry parameter passed through x0.
    pub arg0: u64,
}

/// Set up the runtime environment and entry registers for a suspended thread.
///
/// # Errors
///
/// See [`TcbOp::Configure`].
///
/// # Safety
///
/// Follow the capability and buffer requirements of [`tcb_set_cnode`]. The target address space
/// must support mapping of entry code, stack, and IPC buffer. The caller must initialize IPC
/// buffers that are enabled and set the target thread's user space pointer before usage.
#[inline]
pub unsafe fn tcb_configure(tcb: Cap<Tcb>, config: &TcbConfig) -> Result<()> {
    // SAFETY: Caller exclusively owns the valid buffer. The borrow ends before the system call.
    unsafe {
        let buffer = IpcBuffer::from_ptr(ipc::ipc_buffer());
        buffer.set_cap(0, config.cnode);
        buffer.set_cap(1, config.vspace);
        buffer.set_cap(2, config.buffer_frame);
        buffer.set_mr(4, config.arg0);
    }
    let info = MessageInfo::with_caps(TcbOp::Configure.value(), 3, 5);
    // SAFETY: The caller guarantees that capability operations and memory are valid. Register
    // parameters occupy MR0–MR3.
    let (_, info, mr0) = unsafe {
        call4_1(
            tcb.erase(),
            info,
            config.cnode_data.value(),
            config.ipc_buffer,
            config.sp,
            config.pc,
        )
    };
    decode_status!(info, mr0)
}

/// Set the `CNode` as the root of the capability space for the target thread.
///
/// # Errors
///
/// See [`TcbOp::SetCNode`].
///
/// # Safety
///
/// During invocation, if the `tcb` resolves to a non-empty slot, that slot must hold a `Tcb`
/// capability. Initialize the caller's TLS and IPC buffer. The TLS pointer and kernel binding must
/// refer to the same buffer. Keep the buffer readable, writable and exclusively accessible
/// throughout the call. Avoid conflicting references and aliasing mappings. Configuration must not
/// corrupt live Rust memory, references, or thread contexts. Keep the buffers valid through return.
#[inline]
pub unsafe fn tcb_set_cnode(tcb: Cap<Tcb>, cnode: Cap<CNode>, cnode_data: CapData) -> Result<()> {
    // SAFETY: The caller owns the buffer exclusively. This borrow ends before the syscall.
    unsafe { IpcBuffer::from_ptr(ipc::ipc_buffer()).set_cap(0, cnode) };
    let info = MessageInfo::with_caps(TcbOp::SetCNode.value(), 1, 1);
    // SAFETY: The caller guarantees valid capabilities and a bound IPC buffer.
    let (_, info, mr0) = unsafe { call1_1(tcb.erase(), info, cnode_data.value()) };
    decode_status!(info, mr0)
}

/// Set the target thread's `VSpace` root capability.
///
/// # Errors
///
/// See [`TcbOp::SetVSpace`].
///
/// # Safety
///
/// Follow the capability and buffer requirements of [`tcb_set_cnode`]. The new address space must
/// support mappings required for the next execution of the target thread and
/// binding to existing IPC buffers.
#[inline]
pub unsafe fn tcb_set_vspace(tcb: Cap<Tcb>, vspace: Cap<VSpace>) -> Result<()> {
    // SAFETY: Caller satisfies address space switching and buffer requirements.
    unsafe { set_tcb_cap(tcb, vspace, TcbOp::SetVSpace) }
}

/// Set the IPC buffer's backing frame and user virtual address.
///
/// This call leaves the buffer contents and the target thread's TLS pointer unchanged.
/// The caller must initialize the buffer and set its pointer in TLS.
///
/// # Errors
///
/// See [`TcbOp::SetIpcBuffer`].
///
/// # Safety
///
/// Follow the capability and buffer requirements of [`tcb_set_cnode`]. When setting the current
/// thread, the kernel binding returned must correspond to the user buffer pointer.
#[inline]
pub unsafe fn tcb_set_ipc_buffer(
    tcb: Cap<Tcb>,
    ipc_buffer: u64,
    buffer_frame: Cap<Frame>,
) -> Result<()> {
    // SAFETY: The caller owns the buffer exclusively. This borrow ends before the syscall.
    unsafe { IpcBuffer::from_ptr(ipc::ipc_buffer()).set_cap(0, buffer_frame) };
    let info = MessageInfo::with_caps(TcbOp::SetIpcBuffer.value(), 1, 1);
    // SAFETY: The caller guarantees valid capabilities and a bound IPC buffer.
    let (_, info, mr0) = unsafe { call1_1(tcb.erase(), info, ipc_buffer) };
    decode_status!(info, mr0)
}

/// Set thread priority.
///
/// # Errors
///
/// See [`TcbOp::SetPriority`].
///
/// # Safety
///
/// Follow the capability and buffer requirements of [`tcb_set_cnode`].
#[inline]
pub unsafe fn tcb_set_priority(tcb: Cap<Tcb>, authority: Cap<Tcb>, prio: Priority) -> Result<()> {
    // SAFETY: The caller owns the buffer exclusively. This borrow ends before the syscall.
    unsafe { IpcBuffer::from_ptr(ipc::ipc_buffer()).set_cap(0, authority) };
    let info = MessageInfo::with_caps(TcbOp::SetPriority.value(), 1, 1);
    // SAFETY: The caller guarantees valid capabilities and a bound IPC buffer.
    let (_, info, mr0, mr1) = unsafe { call1_2(tcb.erase(), info, prio.value()) };
    decode_status!(info, mr0, mr1)
}

/// Set the thread's maximum controlled priority (MCP).
///
/// # Errors
///
/// See [`TcbOp::SetMcPriority`].
///
/// # Safety
///
/// Follow the capability and buffer requirements of [`tcb_set_cnode`].
#[inline]
pub unsafe fn tcb_set_mc_priority(tcb: Cap<Tcb>, authority: Cap<Tcb>, mcp: Priority) -> Result<()> {
    // SAFETY: The caller owns the buffer exclusively. This borrow ends before the syscall.
    unsafe { IpcBuffer::from_ptr(ipc::ipc_buffer()).set_cap(0, authority) };
    let info = MessageInfo::with_caps(TcbOp::SetMcPriority.value(), 1, 1);
    // SAFETY: The caller guarantees valid capabilities and a bound IPC buffer.
    let (_, info, mr0, mr1) = unsafe { call1_2(tcb.erase(), info, mcp.value()) };
    decode_status!(info, mr0, mr1)
}

/// Set the default fault endpoint.
///
/// # Errors
///
/// See [`TcbOp::SetFaultEndpoint`].
///
/// # Safety
///
/// Follow the capability and buffer requirements of [`tcb_set_cnode`].
#[inline]
pub unsafe fn tcb_set_fault_endpoint(tcb: Cap<Tcb>, fault_ep: Cap<Endpoint>) -> Result<()> {
    // SAFETY: The caller satisfies the capability and buffer requirements of the fault injection
    // endpoint configuration.
    unsafe { set_tcb_cap(tcb, fault_ep, TcbOp::SetFaultEndpoint) }
}

/// Set the endpoint for budget timeout faults.
///
/// # Errors
///
/// See [`TcbOp::SetTimeoutEndpoint`].
///
/// # Safety
///
/// Follow the capability and buffer requirements of [`tcb_set_cnode`].
#[inline]
pub unsafe fn tcb_set_timeout_endpoint(tcb: Cap<Tcb>, timeout_ep: Cap<Endpoint>) -> Result<()> {
    // SAFETY: The caller satisfies the capability and buffer requirements of the fault injection
    // endpoint configuration.
    unsafe { set_tcb_cap(tcb, timeout_ep, TcbOp::SetTimeoutEndpoint) }
}

/// Set the endpoint for debug faults.
///
/// # Errors
///
/// See [`TcbOp::SetDebugEndpoint`].
///
/// # Safety
///
/// Same as [`tcb_set_timeout_endpoint`].
#[inline]
pub unsafe fn tcb_set_debug_endpoint(tcb: Cap<Tcb>, debug_ep: Cap<Endpoint>) -> Result<()> {
    // SAFETY: The caller satisfies the capability and buffer requirements of the fault injection
    // endpoint configuration.
    unsafe { set_tcb_cap(tcb, debug_ep, TcbOp::SetDebugEndpoint) }
}

#[inline]
unsafe fn set_tcb_cap<T>(tcb: Cap<Tcb>, cap: Cap<T>, op: TcbOp) -> Result<()> {
    // SAFETY: The caller owns the buffer exclusively. This borrow ends before the syscall.
    unsafe { IpcBuffer::from_ptr(ipc::ipc_buffer()).set_cap(0, cap) };
    let info = MessageInfo::with_caps(op.value(), 1, 0);
    // SAFETY: The caller guarantees valid capabilities and a bound IPC buffer.
    let (_, info, mr0) = unsafe { call0_1(tcb.erase(), info) };
    decode_status!(info, mr0)
}

/// Read the specified range of the target context into the IPC buffer at
/// `msg[start..start + count]`, returning `count` on success.
///
/// Request parameters, permissions, and behavior are as specified in [`TcbOp::ReadRegisters`].
///
/// # Errors
///
/// Returns an error if the range is invalid, the target is the current thread, or a writable IPC
/// buffer is missing.
///
/// # Safety
///
/// The `tcb` must point to a valid `Tcb` capability, and the current thread must exclusively hold
/// an initialized IPC buffer. A borrow of the buffer must be dropped prior to the call, and the
/// kernel must be able to write to the buffer.
#[inline]
pub unsafe fn tcb_read_registers(
    tcb: Cap<Tcb>,
    flags: ReadRegistersFlags,
    start: u64,
    count: u64,
) -> Result<u64> {
    let info = MessageInfo::new(TcbOp::ReadRegisters.value(), 3);
    // SAFETY: The caller guarantees that the target capability and IPC buffer are valid.
    let (_, info, mr0) = unsafe { ipc::call3_1(tcb.erase(), info, flags.value(), start, count) };
    decode_status!(info, mr0 => Ok(count))
}

/// Write the IPC buffer's `msg[start..start + count]` into the corresponding
/// range of the target context.
///
/// Request parameters, permissions, and behavior are as specified in [`TcbOp::WriteRegisters`].
///
/// # Errors
///
/// Returns an error if the range is invalid, the target is the current thread, or a non-empty write
/// lacks a readable IPC buffer.
///
/// # Safety
///
/// The `tcb` must point to a valid `Tcb` capability. The written context must be suitable for
/// restoring execution. Keep the thread pointer valid once the target starts using native TLS.
/// Non-empty requests must exclusively hold an initialized and kernel-readable IPC buffer. A borrow
/// of the buffer must be dropped prior to the call.
#[inline]
pub unsafe fn tcb_write_registers(
    tcb: Cap<Tcb>,
    flags: WriteRegistersFlags,
    start: u64,
    count: u64,
) -> Result<()> {
    let info = MessageInfo::new(TcbOp::WriteRegisters.value(), 3);
    // SAFETY: The caller guarantees that the target capability, input data, and
    // buffer binding are valid.
    let (_, info, mr0) = unsafe { ipc::call3_1(tcb.erase(), info, flags.value(), start, count) };
    decode_status!(info, mr0)
}

/// Copy `count` register words between threads, starting at word `start`.
///
/// # Errors
///
/// See [`TcbOp::CopyRegisters`].
///
/// # Safety
///
/// Follow the capability and buffer requirements of [`tcb_set_cnode`].
#[inline]
pub unsafe fn tcb_copy_registers(
    tcb: Cap<Tcb>,
    source: Cap<Tcb>,
    flags: CopyRegistersFlags,
    start: u64,
    count: u64,
) -> Result<()> {
    // SAFETY: The caller owns the buffer exclusively. This borrow ends before the syscall.
    unsafe { IpcBuffer::from_ptr(ipc::ipc_buffer()).set_cap(0, source) };
    let info = MessageInfo::with_caps(TcbOp::CopyRegisters.value(), 1, 3);
    // SAFETY: The caller guarantees valid capabilities and a bound IPC buffer.
    let (_, info, mr0) = unsafe { ipc::call3_1(tcb.erase(), info, flags.value(), start, count) };
    decode_status!(info, mr0)
}

/// Suspend the thread and cancel its current IPC wait.
///
/// # Errors
///
/// See [`TcbOp::Suspend`].
///
/// # Safety
///
/// The `tcb` must point to a valid `Tcb` capability. The suspension operation must not corrupt live
/// memory or thread context.
#[inline]
pub unsafe fn tcb_suspend(tcb: Cap<Tcb>) -> Result<()> {
    let info = MessageInfo::new(TcbOp::Suspend.value(), 0);
    // SAFETY: The caller guarantees that the target supports this ABI operation.
    let (_, info) = unsafe { call0_0(tcb.erase(), info) };
    decode_status!(info)
}

/// Unblock the thread and put it into a runnable state.
///
/// # Errors
///
/// See [`TcbOp::Resume`].
///
/// # Safety
///
/// The `tcb` must point to a valid `Tcb` capability, and the restored thread context must be
/// suitable for continued execution.
#[inline]
pub unsafe fn tcb_resume(tcb: Cap<Tcb>) -> Result<()> {
    let info = MessageInfo::new(TcbOp::Resume.value(), 0);
    // SAFETY: The caller guarantees that the target supports this ABI operation.
    let (_, info) = unsafe { call0_0(tcb.erase(), info) };
    decode_status!(info)
}

/// Let a notification wake a thread waiting to receive on an endpoint.
///
/// # Errors
///
/// See [`TcbOp::BindNotification`].
///
/// # Safety
///
/// Follow the capability and buffer requirements of [`tcb_set_cnode`].
#[inline]
pub unsafe fn tcb_bind_notification(tcb: Cap<Tcb>, ntfn: Cap<Notification>) -> Result<()> {
    // SAFETY: The caller owns the buffer exclusively. This borrow ends before the syscall.
    unsafe { IpcBuffer::from_ptr(ipc::ipc_buffer()).set_cap(0, ntfn) };
    let info = MessageInfo::with_caps(TcbOp::BindNotification.value(), 1, 0);
    // SAFETY: The caller guarantees valid capabilities and a bound IPC buffer.
    let (_, info, mr0) = unsafe { call0_1(tcb.erase(), info) };
    decode_status!(info, mr0)
}

/// Unbind the notification object from the thread.
///
/// # Errors
///
/// See [`TcbOp::UnbindNotification`].
///
/// # Safety
///
/// The `tcb` must point to a valid `Tcb` capability. The caller must maintain synchronization
/// between threads and notification objects.
#[inline]
pub unsafe fn tcb_unbind_notification(tcb: Cap<Tcb>) -> Result<()> {
    let info = MessageInfo::new(TcbOp::UnbindNotification.value(), 0);
    // SAFETY: The caller guarantees that the target supports this ABI operation.
    let (_, info) = unsafe { call0_0(tcb.erase(), info) };
    decode_status!(info)
}
