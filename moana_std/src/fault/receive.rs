//! Receive a message from a fault endpoint and decode it by label.

use moa_uapi::{Badge, Cap, Endpoint, Fault, FaultLabel, MessageInfo, Reply};

use super::{DebugFault, FaultDecodeError, TimeoutFault, debug, message, timeout};
use crate::{cap, ipc};

/// Receive once from endpoint, return endpoint badge and corresponding fault details.
/// Faults from MR4 and later message words are to be read from the current thread's IPC buffer.
///
/// # Errors
///
/// Return decoding errors for unknown tags, truncated messages, or invalid fields.
/// Received, the caller must still manage the reply relationship.
///
/// # Safety
///
/// Endpoints, reply objects, and IPC buffers must satisfy the reception requirements of
/// [`ipc::recv_call4`].
/// The TLS buffer pointer used for long messages must be bound to the current thread's kernel
/// context, the buffer must be initialized, and must be readable and exclusively accessible by the
/// current thread prior to decoding completion.
pub unsafe fn recv_fault(
    ep: Cap<Endpoint>,
    reply: Cap<Reply>,
) -> Result<(Badge, Fault), FaultDecodeError> {
    // SAFETY: The caller guarantees that the endpoint, reply object, and receive buffer meet the
    // requirements for this receive operation.
    let (badge, info, mr0, mr1, mr2, mr3) = unsafe { ipc::recv_call4(ep.into(), reply) };
    let tail = if info.nr_mrs() > 4 {
        // SAFETY: Received, non-null pointer points to a receive buffer that is initialized and
        // exclusively owned by the current thread.
        unsafe { ipc::ipc_buffer().as_ref() }.map_or(&[][..], |buffer| &buffer.msg[4..])
    } else {
        &[]
    };
    Ok((badge, decode_fault(info, mr0, mr1, mr2, mr3, tail)?))
}

/// Parse a received fault message into detailed information that can be independently saved.
///
/// When sharing endpoints, first verify the message originates from a fault endpoint capability
/// using the agreed-upon badge, then pass the received message header and MR0–MR3. `tail` is
/// calculated from MR4. For short messages, pass `&[]`. For long messages, use the `msg[4..]`
/// portion of the current IPC buffer. Complete parsing before the next IPC covers these message
/// words, or pass in pre-saved message words.
///
/// # Errors
///
/// Return an error when tag is unknown, message length is insufficient, or
/// field violates the protocol.
pub fn decode_fault(
    info: MessageInfo,
    mr0: u64,
    mr1: u64,
    mr2: u64,
    mr3: u64,
    tail: &[u64],
) -> Result<Fault, FaultDecodeError> {
    let label = FaultLabel::try_from(info.label())
        .ok_or(FaultDecodeError::UnexpectedLabel(info.label()))?;
    match label {
        FaultLabel::Capability => {
            let count = message::words(info, label)?;
            if count < 4 {
                return Err(FaultDecodeError::Truncated { expected: 4, actual: count });
            }
            let words = cap::lookup_words(mr3).ok_or(FaultDecodeError::InvalidPayload)?;
            message::require(count, 3 + words, 4 + tail.len())?;
            let reason = cap::decode_lookup(
                mr3,
                if words >= 2 { tail[0] } else { 0 },
                if words >= 3 { tail[1] } else { 0 },
                || tail[2],
            )
            .ok_or(FaultDecodeError::InvalidPayload)?;
            Ok(Fault::Capability { pc: mr0, address: mr1, receive: message::flag(mr2)?, reason })
        },
        FaultLabel::UnknownSyscall => {
            message::require(message::words(info, label)?, 11, 4 + tail.len())?;
            Ok(Fault::UnknownSyscall {
                args: [mr0, mr1, mr2, mr3, tail[0], tail[1], tail[2], tail[3]],
                number: tail[4],
                pc: tail[5],
                sp: tail[6],
            })
        },
        FaultLabel::UserException => {
            message::require(message::words(info, label)?, 4, 4)?;
            Ok(Fault::UserException { pc: mr0, sp: mr1, spsr: mr2, esr: mr3 })
        },
        FaultLabel::Timeout => {
            let TimeoutFault { badge, consumed_ns } = timeout::payload(info, mr0, mr1)?;
            Ok(Fault::Timeout { badge, consumed_ns })
        },
        FaultLabel::Debug => {
            let DebugFault { pc, kind, address, id } = debug::payload(info, mr0, mr1, mr2, mr3)?;
            Ok(Fault::Debug { pc, kind, address, id })
        },
        FaultLabel::Vm => {
            message::require(message::words(info, label)?, 4, 4)?;
            Ok(Fault::Vm { pc: mr0, address: mr1, esr: mr2, instruction: message::flag(mr3)? })
        },
    }
}
