//! Binding of thread hardware debug context and register configuration.

pub use moa_uapi::{
    BreakpointAccess, BreakpointId, BreakpointSize, BreakpointSpec, BreakpointState,
    BreakpointType, DebugContext,
};
use moa_uapi::{Cap, DebugContextOp, IpcBuffer, MessageInfo, Tcb};

use super::error::{Error, Result, decode_status};
use crate::ipc::{call0_0, call0_1, call1_1, call1_4, call2_1, call4_1, ipc_buffer};

/// Bind the debug context to the target thread.
///
/// # Errors
///
/// Return an object operation error if either side already has a binding.
///
/// # Safety
///
/// The IPC buffer for the calling thread must be valid, initialized, and exclusive. A Rust borrow
/// must be dropped prior to the call.
#[inline]
pub unsafe fn debug_bind(debug: Cap<DebugContext>, tcb: Cap<Tcb>) -> Result<()> {
    // SAFETY: Caller owns the IPC buffer exclusively. Cap0 carries the target TCB.
    unsafe { IpcBuffer::from_ptr(ipc_buffer()).set_cap(0, tcb) };
    let info = MessageInfo::with_caps(DebugContextOp::Bind.value(), 1, 0);
    // SAFETY: The caller guarantees that the target thread and debugging context binding is valid.
    let (_, info, mr0) = unsafe { call0_1(debug.erase(), info) };
    decode_status!(info, mr0)
}

/// Unbind debug context from thread.
///
/// # Errors
///
/// Returns an object operation error when context is not bound.
///
/// # Safety
///
/// The caller must maintain the debugging state of the target thread.
#[inline]
pub unsafe fn debug_unbind(debug: Cap<DebugContext>) -> Result<()> {
    let info = MessageInfo::new(DebugContextOp::Unbind.value(), 0);
    // SAFETY: The caller is responsible for the debugging state of the target thread.
    let (_, info) = unsafe { call0_0(debug.erase(), info) };
    decode_status!(info)
}

/// Set a breakpoint, watchpoint, or step, and return its ID.
///
/// # Errors
///
/// See [`DebugContextOp::SetBreakpoint`]. Returns [`Error::InvalidReply`]
/// when a valid ID is missing.
///
/// # Safety
///
/// Same as [`debug_bind`].
#[inline]
pub unsafe fn debug_set_breakpoint(
    debug: Cap<DebugContext>,
    spec: &BreakpointSpec,
) -> Result<BreakpointId> {
    let label = DebugContextOp::SetBreakpoint.value();
    let debug = debug.erase();
    let (_, info, mr0) = match *spec {
        BreakpointSpec::Instruction { addr } => {
            let info = MessageInfo::new(label, 2);
            // SAFETY: The caller guarantees a valid breakpoint request and a bound IPC buffer.
            unsafe { call2_1(debug, info, BreakpointType::Instruction.value(), addr) }
        },
        BreakpointSpec::Data { addr, size, access } => {
            let info = MessageInfo::new(label, 4);
            // SAFETY: The caller guarantees a valid breakpoint request and a bound IPC buffer.
            unsafe {
                call4_1(
                    debug,
                    info,
                    BreakpointType::Data.value(),
                    addr,
                    size.value(),
                    access.value(),
                )
            }
        },
        BreakpointSpec::SingleStep { count } => {
            let info = MessageInfo::new(label, 2);
            // SAFETY: The caller guarantees the target thread's debugging state, and parameter
            // ordering follows UAPI.
            unsafe { call2_1(debug, info, BreakpointType::SingleStep.value(), count) }
        },
    };
    decode_status!(info, mr0 => {
        let id = BreakpointId::from(mr0);
        if info.nr_mrs() == 1 && !id.is_none() {
            Ok(id)
        } else {
            Err(Error::InvalidReply)
        }
    })
}

/// Query current breakpoint, watchpoint, or step settings by ID.
///
/// # Errors
///
/// Return kernel error, short reply, or field encoding error.
///
/// # Safety
///
/// Same as [`debug_bind`].
#[inline]
pub unsafe fn debug_get_breakpoint(
    debug: Cap<DebugContext>,
    id: BreakpointId,
) -> Result<BreakpointState> {
    let info = MessageInfo::new(DebugContextOp::GetBreakpoint.value(), 1);
    // SAFETY: The caller guarantees valid capabilities and a bound IPC buffer.
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { call1_4(debug.erase(), info, id.value()) };
    decode_status!(info, mr0 => {
        breakpoint_result(info.nr_mrs(), &[mr0, mr1, mr2, mr3], || {
            // SAFETY: MR4 is confirmed to be valid with successful reply. The caller guarantees the
            // buffer is readable.
            unsafe { (*ipc_buffer()).mr(4) }
        })
    })
}

/// Disable and clear a specified breakpoint, watchpoint, or step.
///
/// # Errors
///
/// See [`DebugContextOp::UnsetBreakpoint`].
///
/// # Safety
///
/// Same as [`debug_set_breakpoint`].
#[inline]
pub unsafe fn debug_unset_breakpoint(debug: Cap<DebugContext>, id: BreakpointId) -> Result<()> {
    let info = MessageInfo::new(DebugContextOp::UnsetBreakpoint.value(), 1);
    // SAFETY: The caller guarantees that the target supports this ABI operation.
    let (_, info, mr0) = unsafe { call1_1(debug.erase(), info, id.value()) };
    decode_status!(info, mr0)
}

#[inline]
fn breakpoint_result(
    count: u64,
    &[kind, argument, size, access]: &[u64; 4],
    enabled: impl FnOnce() -> u64,
) -> Result<BreakpointState> {
    if count != 5 {
        return Err(Error::InvalidReply);
    }
    let kind = BreakpointType::try_from(kind).ok_or(Error::InvalidReply)?;
    let state = match kind {
        BreakpointType::Instruction => BreakpointState::Instruction { addr: argument },
        BreakpointType::Data => BreakpointState::Data {
            addr: argument,
            size: BreakpointSize::from_bytes(size).ok_or(Error::InvalidReply)?,
            access: BreakpointAccess::try_from(access).ok_or(Error::InvalidReply)?,
        },
        BreakpointType::SingleStep => BreakpointState::SingleStep { remaining: argument },
    };
    let active = kind != BreakpointType::SingleStep || argument != 0;
    if enabled() != u64::from(active) {
        return Err(Error::InvalidReply);
    }
    Ok(state)
}

#[cfg(test)]
mod tests {
    use moa_uapi::{BreakpointAccess, BreakpointSize, BreakpointState, BreakpointType};

    use super::breakpoint_result;
    use crate::cap::Error;

    #[test]
    fn breakpoint_result_checks_length_and_decodes_by_kind() {
        let data = BreakpointType::Data.value();
        let access = BreakpointAccess::ReadWrite;
        let head = [data, 0x4000, 8, access.value()];
        assert_eq!(
            breakpoint_result(4, &head, || panic!("reply has no MR4")),
            Err(Error::InvalidReply)
        );
        assert_eq!(
            breakpoint_result(5, &head, || 1),
            Ok(BreakpointState::Data { addr: 0x4000, size: BreakpointSize::BYTES_8, access })
        );
        assert_eq!(
            breakpoint_result(5, &[data, 0x4000, 3, 0], || panic!("invalid size")),
            Err(Error::InvalidReply)
        );
        let step = BreakpointType::SingleStep.value();
        assert_eq!(
            breakpoint_result(5, &[step, 0, 0, 0], || 0),
            Ok(BreakpointState::SingleStep { remaining: 0 })
        );
        assert_eq!(breakpoint_result(5, &[3, 0x4000, 0, 0], || 1), Err(Error::InvalidReply));
    }
}
