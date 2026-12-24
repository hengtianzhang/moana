//! Decode budget timeout faults in user space.

use moa_time::TimeNs;
use moa_uapi::{Badge, Cap, Endpoint, FaultLabel, MessageInfo, Reply};

use super::{FaultDecodeError, message};
use crate::ipc;

/// Details of budget timeout faults.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimeoutFault {
    /// Badge configured for scheduling context.
    pub badge: u64,
    /// Time budget consumed.
    pub consumed_ns: TimeNs,
}

pub(super) fn payload(
    info: MessageInfo,
    mr0: u64,
    mr1: u64,
) -> Result<TimeoutFault, FaultDecodeError> {
    let count = message::words(info, FaultLabel::Timeout)?;
    message::require(count, 2, 2)?;
    Ok(TimeoutFault { badge: mr0, consumed_ns: TimeNs::from(mr1) })
}

/// Receive once from the timeout endpoint, return the endpoint badge and timeout budget details.
/// [`TimeoutFault::badge`] is the badge configured for the scheduling context.
///
/// # Errors
///
/// Return a decode error when the message does not conform to the timeout fault protocol. Reception
/// is complete. The caller must still manage the reply relationship.
///
/// # Safety
///
/// Endpoints, reply objects, and IPC buffers must satisfy the reception requirements of
/// [`ipc::recv_call2`].
pub unsafe fn recv_fault_timeout(
    ep: Cap<Endpoint>,
    reply: Cap<Reply>,
) -> Result<(Badge, TimeoutFault), FaultDecodeError> {
    // SAFETY: The caller guarantees that the endpoint receive, reply object, and buffer satisfy the
    // receive requirements.
    let (badge, info, mr0, mr1) = unsafe { ipc::recv_call2(ep.into(), reply) };
    Ok((badge, payload(info, mr0, mr1)?))
}

#[cfg(test)]
mod tests {
    use moa_time::TimeNs;
    use moa_uapi::{FaultLabel, MessageInfo};

    use super::FaultDecodeError;

    #[test]
    fn timeout_uses_only_two_registers() {
        let info = MessageInfo::new(FaultLabel::Timeout.value(), 2);
        let timeout = super::payload(info, 25, 26).unwrap();
        assert_eq!(timeout.badge, 25);
        assert_eq!(timeout.consumed_ns, TimeNs::from(26));
    }

    #[test]
    fn decoders_reject_truncated_messages_and_extra_fields() {
        let label = FaultLabel::Timeout.value();
        assert_eq!(
            super::payload(MessageInfo::new(label, 1), 0, 0),
            Err(FaultDecodeError::Truncated { expected: 2, actual: 1 })
        );
        for info in [
            MessageInfo::new(label, 3),
            MessageInfo::with_caps(label, 1, 2),
            MessageInfo::received(label, 1, 0, 2),
        ] {
            assert_eq!(super::payload(info, 0, 0), Err(FaultDecodeError::InvalidPayload));
        }
    }
}
