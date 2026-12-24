//! Shared message header and field validation for fault decoding.

use moa_uapi::{FaultLabel, MessageInfo};

/// Reason the received message does not match the selected fault decoder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultDecodeError {
    /// The received label does not match the selected fault type.
    UnexpectedLabel(u64),
    /// Too few message words were delivered or are available to read.
    Truncated {
        /// Required length.
        expected: usize,
        /// Actual readable word count.
        actual: usize,
    },
    /// Message contains extra fields or invalid values.
    InvalidPayload,
}

pub(super) fn words(info: MessageInfo, label: FaultLabel) -> Result<usize, FaultDecodeError> {
    if info.label() != label.value() {
        return Err(FaultDecodeError::UnexpectedLabel(info.label()));
    }
    if info.extra_caps() != 0 || info.caps_unwrapped() != 0 {
        return Err(FaultDecodeError::InvalidPayload);
    }
    Ok(usize::from(info.nr_mrs().truncate::<u8>()))
}

pub(super) fn require(
    count: usize,
    expected: usize,
    available: usize,
) -> Result<(), FaultDecodeError> {
    let actual = count.min(available);
    if count > expected {
        Err(FaultDecodeError::InvalidPayload)
    } else if actual < expected {
        Err(FaultDecodeError::Truncated { expected, actual })
    } else {
        Ok(())
    }
}

pub(super) const fn flag(word: u64) -> Result<bool, FaultDecodeError> {
    match word {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(FaultDecodeError::InvalidPayload),
    }
}
