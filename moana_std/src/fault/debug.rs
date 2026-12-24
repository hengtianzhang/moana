//! Decode debug faults in user space.

use moa_uapi::{
    Badge, BreakpointId, BreakpointType, Cap, Endpoint, FaultLabel, MessageInfo, Reply,
};

use super::{FaultDecodeError, message};
use crate::ipc;

/// Details of the debugging fault.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DebugFault {
    /// Faulting instruction address.
    pub pc: u64,
    /// Types that trigger debug faults.
    pub kind: BreakpointType,
    /// Trigger address.
    pub address: u64,
    /// The breakpoint ID assigned by the target; [`BreakpointId::NONE`] if no corresponding
    /// configuration exists.
    pub id: BreakpointId,
}

pub(super) fn payload(
    info: MessageInfo,
    mr0: u64,
    mr1: u64,
    mr2: u64,
    mr3: u64,
) -> Result<DebugFault, FaultDecodeError> {
    let count = message::words(info, FaultLabel::Debug)?;
    message::require(count, 4, 4)?;
    let kind = BreakpointType::try_from(mr1).ok_or(FaultDecodeError::InvalidPayload)?;
    Ok(DebugFault { pc: mr0, kind, address: mr2, id: BreakpointId::from(mr3) })
}

/// Receive once from the debug endpoint, return the endpoint badge and debug details.
///
/// # Errors
///
/// Return a decode error when the message does not conform to the debug fault protocol. Reception
/// is complete. The caller must still manage the reply relationship.
///
/// # Safety
///
/// Endpoints, reply objects, and IPC buffers must satisfy the reception requirements of
/// [`ipc::recv_call4`].
pub unsafe fn recv_fault_debug(
    ep: Cap<Endpoint>,
    reply: Cap<Reply>,
) -> Result<(Badge, DebugFault), FaultDecodeError> {
    // SAFETY: The caller guarantees that the endpoint receive, reply object, and buffer satisfy the
    // receive requirements.
    let (badge, info, mr0, mr1, mr2, mr3) = unsafe { ipc::recv_call4(ep.into(), reply) };
    Ok((badge, payload(info, mr0, mr1, mr2, mr3)?))
}

#[cfg(test)]
mod tests {
    use moa_uapi::{BreakpointId, BreakpointType, FaultLabel, MessageInfo};

    use super::{DebugFault, FaultDecodeError};

    #[test]
    fn debug_decodes_configured_and_unconfigured_breakpoints() {
        let info = MessageInfo::new(FaultLabel::Debug.value(), 4);
        let debug = super::payload(info, 27, 0, 28, 29).unwrap();
        assert_eq!(debug, DebugFault {
            pc: 27,
            kind: BreakpointType::Data,
            address: 28,
            id: BreakpointId::from(29),
        });
        let brk = super::payload(info, 28, BreakpointType::Instruction.value(), 28, 0).unwrap();
        assert_eq!(brk.kind, BreakpointType::Instruction);
        assert_eq!(brk.id, BreakpointId::NONE);
        assert_eq!(super::payload(info, 0, u64::MAX, 0, 0), Err(FaultDecodeError::InvalidPayload));
    }

    #[test]
    fn rejects_timeout_label() {
        let info = MessageInfo::new(FaultLabel::Timeout.value(), 2);
        assert_eq!(
            super::payload(info, 25, 26, 0, 0),
            Err(FaultDecodeError::UnexpectedLabel(FaultLabel::Timeout.value()))
        );
    }
}
