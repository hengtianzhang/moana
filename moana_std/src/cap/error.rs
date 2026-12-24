//! Error codes and message words when decoding capability call fails.

use core::fmt::Display;
use core::{error, fmt, result};

use moa_uapi::MessageInfo;
pub use moa_uapi::{ErrorCode, LookupError};

use crate::ipc::ipc_buffer;

/// Capability call failure and its details.
///
/// Errors are returned by value, allowing the IPC buffer to be reused after a subsequent call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Invalid parameter.
    InvalidArgument {
        /// Parameter index.
        index: u64,
    },
    /// Capability is not applicable to this operation.
    InvalidCapability {
        /// Capability parameter index.
        index: u64,
    },
    /// The object does not support this operation, or the current state does not allow execution.
    IllegalOperation,
    /// Parameter out of allowed range.
    OutOfRange {
        /// Lower bound allowed.
        min: u64,
        /// Upper limit allowed.
        max: u64,
    },
    /// Address or range does not meet alignment requirements.
    Unaligned,
    /// Capability lookup failure within an object method.
    FailedLookup {
        /// True indicates source lookup, false indicates destination lookup.
        is_source: bool,
        /// Specifically identify the cause of the lookup failure.
        reason: LookupError,
    },
    /// Message lacks a message word or carries a capability.
    TruncatedMessage,
    /// An object or capability already exists at the target location. It must be deleted first.
    DeleteFirst,
    /// There are still derived capabilities. They must be revoked first.
    RevokeFirst,
    /// Insufficient memory available.
    NotEnoughMemory {
        /// Remaining byte count.
        remaining: u64,
    },
    /// The current resource state does not permit this operation. It may be retried
    /// after the state has changed.
    ResourceBusy,
    /// Response lacks required fields, or field encoding does not conform to the result type.
    InvalidReply,
    /// Undefined error code. The message field is not semantically interpreted.
    Unknown {
        /// Original label in the reply.
        label: u64,
    },
}

impl Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidArgument { index } => write!(f, "invalid argument {index}"),
            Self::InvalidCapability { index } => write!(f, "invalid capability {index}"),
            Self::IllegalOperation => f.write_str("illegal operation"),
            Self::OutOfRange { min, max } => write!(f, "argument outside range {min}..={max}"),
            Self::Unaligned => f.write_str("alignment error"),
            Self::FailedLookup { is_source, reason } => {
                let side = if *is_source { "source" } else { "destination" };
                write!(f, "{side} lookup failed: {reason:?}")
            },
            Self::TruncatedMessage => f.write_str("truncated message"),
            Self::DeleteFirst => f.write_str("delete existing object first"),
            Self::RevokeFirst => f.write_str("revoke derived capabilities first"),
            Self::NotEnoughMemory { remaining } => {
                write!(f, "not enough memory: {remaining} bytes remaining")
            },
            Self::ResourceBusy => f.write_str("resource busy"),
            Self::InvalidReply => f.write_str("invalid object reply"),
            Self::Unknown { label } => write!(f, "unknown object error {label}"),
        }
    }
}

impl error::Error for Error {}

/// The result of a user space capability call. The success value is defined by the specific method.
pub type Result<T> = result::Result<T, Error>;

/// Check reply status and select incorrect decode based on the MR count in the actual parameters.
///
/// Use `=>` to specify a success result. Otherwise, return `Ok(())`. When four MRs are passed, the
/// caller must satisfy the [`decode_error4`] requirements for the IPC buffer.
macro_rules! decode_status {
    ($info:expr $(, $mr:expr)* $(,)?) => {
        $crate::cap::error::decode_status!($info $(, $mr)* => Ok(()))
    };
    ($info:expr $(, $mr:expr)* => $success:expr $(,)?) => {{
        use $crate::cap::error::ErrorCode;

        let reply_info = $info;
        if reply_info.label() == ErrorCode::NoError.value() {
            $success
        } else {
            $crate::cap::error::decode_status!(@error reply_info $(, $mr)*)
        }
    }};
    (@error $info:expr) => {
        $crate::cap::error::decode_error0($info)
    };
    (@error $info:expr, $mr0:expr) => {
        $crate::cap::error::decode_error1($info, $mr0)
    };
    (@error $info:expr, $mr0:expr, $mr1:expr) => {
        $crate::cap::error::decode_error2($info, $mr0, $mr1)
    };
    (@error $info:expr, $mr0:expr, $mr1:expr, $mr2:expr, $mr3:expr) => {
        $crate::cap::error::decode_error4($info, $mr0, $mr1, $mr2, $mr3)
    };
}

pub(super) use decode_status;

#[cold]
#[inline(never)]
pub(super) fn decode_error0<T>(info: MessageInfo) -> Result<T> {
    Err(error_from_status(info, error_without_mrs))
}

#[cold]
#[inline(never)]
pub(super) fn decode_error1<T>(info: MessageInfo, mr0: u64) -> Result<T> {
    Err(error_from_status(info, |code| error_with_one_mr(code, info.nr_mrs(), mr0)))
}

#[cold]
#[inline(never)]
pub(super) fn decode_error2<T>(info: MessageInfo, mr0: u64, mr1: u64) -> Result<T> {
    Err(error_from_status(info, |code| error_with_two_mrs(code, info.nr_mrs(), mr0, mr1)))
}

/// Extract only the required fields from error codes in the failure branch, without writing back
/// the register message word.
///
/// # Safety
///
/// Five-word reply for `GuardMismatch`: IPC buffer valid, no concurrent writes. The kernel must
/// have completed the reply write, and the MR4 of the buffer must have been initialized.
#[cold]
#[inline(never)]
pub(super) unsafe fn decode_error4<T>(
    info: MessageInfo,
    mr0: u64,
    mr1: u64,
    mr2: u64,
    mr3: u64,
) -> Result<T> {
    // Directly return the calling side's Result layout, enabling failure branches of large results
    // to be tail-called.
    Err(error_from_status(info, |code| {
        let count = info.nr_mrs();
        match code {
            ErrorCode::FailedLookup
                if lookup_words(mr1).is_some_and(|words| count > words as u64) =>
            {
                let reason = decode_lookup(mr1, mr2, mr3, || {
                    // SAFETY: Only a five-word guard mismatch reply reads MR4. The caller
                    // guarantees that the buffer is valid.
                    unsafe { (*ipc_buffer()).mr(4) }
                });
                match reason {
                    Some(reason) => Error::FailedLookup { is_source: mr0 != 0, reason },
                    None => Error::InvalidReply,
                }
            },
            _ => error_with_two_mrs(code, count, mr0, mr1),
        }
    }))
}

#[inline(always)]
fn error_from_status(info: MessageInfo, decode: impl FnOnce(ErrorCode) -> Error) -> Error {
    match ErrorCode::try_from(info.label()) {
        Some(code) => decode(code),
        None => Error::Unknown { label: info.label() },
    }
}

#[inline(always)]
const fn error_without_mrs(code: ErrorCode) -> Error {
    match code {
        ErrorCode::ResourceBusy => Error::ResourceBusy,
        ErrorCode::IllegalOperation => Error::IllegalOperation,
        ErrorCode::AlignmentError => Error::Unaligned,
        ErrorCode::TruncatedMessage => Error::TruncatedMessage,
        ErrorCode::DeleteFirst => Error::DeleteFirst,
        ErrorCode::RevokeFirst => Error::RevokeFirst,
        _ => Error::InvalidReply,
    }
}

#[inline(always)]
const fn error_with_one_mr(code: ErrorCode, count: u64, mr0: u64) -> Error {
    match code {
        ErrorCode::InvalidArgument if count >= 1 => Error::InvalidArgument { index: mr0 },
        ErrorCode::InvalidCapability if count >= 1 => Error::InvalidCapability { index: mr0 },
        ErrorCode::NotEnoughMemory if count >= 1 => Error::NotEnoughMemory { remaining: mr0 },
        _ => error_without_mrs(code),
    }
}

#[inline(always)]
const fn error_with_two_mrs(code: ErrorCode, count: u64, mr0: u64, mr1: u64) -> Error {
    match code {
        ErrorCode::RangeError if count >= 2 => Error::OutOfRange { min: mr0, max: mr1 },
        _ => error_with_one_mr(code, count, mr0),
    }
}

pub(crate) const fn lookup_words(tag: u64) -> Option<usize> {
    match tag {
        1 => Some(1),
        2 => Some(2),
        3 => Some(3),
        4 => Some(4),
        _ => None,
    }
}

/// The caller has verified message length by index. Only when guard mismatch occurs is
/// the trailing bitfield read.
pub(crate) fn decode_lookup(
    tag: u64,
    bits_left: u64,
    detail: u64,
    guard_bits: impl FnOnce() -> u64,
) -> Option<LookupError> {
    fn bits(value: u64) -> Option<u8> {
        (value <= 64).then_some(value.truncate())
    }

    match tag {
        1 => Some(LookupError::InvalidRoot),
        2 => Some(LookupError::MissingCapability { bits_left: bits(bits_left)? }),
        3 => Some(LookupError::DepthMismatch {
            bits_left: bits(bits_left)?,
            required_bits: bits(detail)?,
        }),
        4 => Some(LookupError::GuardMismatch {
            bits_left: bits(bits_left)?,
            guard_bits: bits(guard_bits())?,
            guard: detail,
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use core::mem::MaybeUninit;

    use moa_uapi::{ErrorCode, IpcBuffer, MessageInfo};

    use super::{Error, LookupError, decode_error4, decode_lookup};

    #[test]
    fn register_errors_decode_without_accessing_the_buffer() {
        for (code, count, mr0, mr1, expected) in [
            (ErrorCode::InvalidArgument, 1, 7, 0, Error::InvalidArgument { index: 7 }),
            (ErrorCode::InvalidCapability, 1, 2, 0, Error::InvalidCapability { index: 2 }),
            (ErrorCode::RangeError, 2, 1, u64::MAX, Error::OutOfRange { min: 1, max: u64::MAX }),
            (ErrorCode::NotEnoughMemory, 1, u64::MAX, 0, Error::NotEnoughMemory {
                remaining: u64::MAX,
            }),
            (ErrorCode::IllegalOperation, 0, 91, 92, Error::IllegalOperation),
            (ErrorCode::AlignmentError, 0, 91, 92, Error::Unaligned),
            (ErrorCode::TruncatedMessage, 0, 91, 92, Error::TruncatedMessage),
            (ErrorCode::ResourceBusy, 0, 91, 92, Error::ResourceBusy),
            (ErrorCode::DeleteFirst, 0, 91, 92, Error::DeleteFirst),
            (ErrorCode::RevokeFirst, 0, 91, 92, Error::RevokeFirst),
        ] {
            let info = MessageInfo::new(code.value(), count);
            // SAFETY: These errors use only register message words.
            let result = unsafe { decode_error4::<()>(info, mr0, mr1, 93, 94) };
            assert_eq!(result, Err(expected));
        }
    }

    #[test]
    fn status_decodes_only_the_retained_message_words() {
        let success = MessageInfo::new(ErrorCode::NoError.value(), 0);
        assert_eq!(decode_status!(success), Ok(()));
        assert_eq!(decode_status!(success => Ok(7)), Ok(7));

        let illegal_operation = MessageInfo::new(ErrorCode::IllegalOperation.value(), 0);
        assert_eq!(decode_status!(illegal_operation), Err(Error::IllegalOperation));

        let invalid_capability = MessageInfo::new(ErrorCode::InvalidCapability.value(), 1);
        assert_eq!(decode_status!(invalid_capability), Err(Error::InvalidReply));
        assert_eq!(
            decode_status!(invalid_capability, 7),
            Err(Error::InvalidCapability { index: 7 })
        );
        assert_eq!(
            decode_status!(invalid_capability, 0 => Ok(7)),
            Err(Error::InvalidCapability { index: 0 })
        );

        let range_error = MessageInfo::new(ErrorCode::RangeError.value(), 2);
        assert_eq!(decode_status!(range_error, 1 => Ok(0u64)), Err(Error::InvalidReply));
        assert_eq!(
            decode_status!(range_error, 1, 64 => Ok(0u64)),
            Err(Error::OutOfRange { min: 1, max: 64 })
        );
        let truncated_range = MessageInfo::new(ErrorCode::RangeError.value(), 1);
        assert_eq!(decode_status!(truncated_range, 1, 64), Err(Error::InvalidReply));

        let failed_lookup = MessageInfo::new(ErrorCode::FailedLookup.value(), 4);
        let kind = 3;
        assert_eq!(decode_status!(failed_lookup, 0, kind), Err(Error::InvalidReply));
        // SAFETY: A depth mismatch reply uses only the four words in registers.
        assert_eq!(
            unsafe { decode_status!(failed_lookup, 0, kind, 3, 9) },
            Err(Error::FailedLookup {
                is_source: false,
                reason: LookupError::DepthMismatch { bits_left: 3, required_bits: 9 },
            })
        );
    }

    #[test]
    fn lookup_reasons_use_only_their_declared_registers() {
        for (kind, count, mr2, mr3, reason) in [
            (1, 2, 91, 92, LookupError::InvalidRoot),
            (2, 3, 64, 92, LookupError::MissingCapability { bits_left: 64 }),
            (3, 4, 3, 9, LookupError::DepthMismatch { bits_left: 3, required_bits: 9 }),
        ] {
            for is_source in [false, true] {
                let info = MessageInfo::new(ErrorCode::FailedLookup.value(), count);
                // SAFETY: These lookup errors use only register-message words.
                let result =
                    unsafe { decode_error4::<()>(info, u64::from(is_source), kind, mr2, mr3) };
                assert_eq!(result, Err(Error::FailedLookup { is_source, reason }));
            }
        }
    }

    #[test]
    fn guard_detail_is_owned_and_decoding_never_changes_the_buffer() {
        let mut storage = MaybeUninit::<IpcBuffer>::uninit();
        // SAFETY: Local storage has correct size and alignment, and exclusive access.
        let buffer = unsafe { IpcBuffer::init(storage.as_mut_ptr()) };
        buffer.msg.fill(73);
        buffer.set_mr(4, 64);
        let before = buffer.msg;
        let kind = 4;
        let reason = decode_lookup(kind, 64, u64::MAX, || buffer.mr(4));
        assert_eq!(buffer.msg, before);
        buffer.msg.fill(0);
        assert_eq!(
            reason,
            Some(LookupError::GuardMismatch { bits_left: 64, guard_bits: 64, guard: u64::MAX })
        );
        for guard_bits in [65, 256, u64::MAX] {
            buffer.set_mr(4, guard_bits);
            assert_eq!(decode_lookup(kind, 64, 0, || buffer.mr(4)), None);
            assert_eq!(buffer.mr(4), guard_bits);
        }
    }

    #[test]
    fn incomplete_or_invalid_details_do_not_become_typed_values() {
        for (code, count, mr0, mr1, mr2, mr3) in [
            (ErrorCode::NoError, 0, 0, 0, 0, 0),
            (ErrorCode::InvalidArgument, 0, 91, 92, 93, 94),
            (ErrorCode::InvalidCapability, 0, 91, 92, 93, 94),
            (ErrorCode::RangeError, 1, 91, 92, 93, 94),
            (ErrorCode::NotEnoughMemory, 0, 91, 92, 93, 94),
            (ErrorCode::FailedLookup, 1, 0, 1, 0, 0),
            (ErrorCode::FailedLookup, 2, 0, 2, 0, 0),
            (ErrorCode::FailedLookup, 3, 0, 3, 0, 0),
            (ErrorCode::FailedLookup, 4, 0, 4, 0, 0),
            (ErrorCode::FailedLookup, 3, 0, 2, 65, 0),
            (ErrorCode::FailedLookup, 3, 0, 2, 256, 0),
            (ErrorCode::FailedLookup, 4, 0, 3, 0, u64::MAX),
            (ErrorCode::FailedLookup, 2, 0, 777, 0, 0),
        ] {
            let info = MessageInfo::new(code.value(), count);
            // SAFETY: Each message header specifies fewer than five words, so
            // decoding never reads MR4.
            let result = unsafe { decode_error4::<()>(info, mr0, mr1, mr2, mr3) };
            assert_eq!(result, Err(Error::InvalidReply));
        }
        let info = MessageInfo::new(777, 0);
        // SAFETY: Unknown error codes require no buffer access.
        assert_eq!(
            unsafe { decode_error4::<()>(info, 0, 0, 0, 0) },
            Err(Error::Unknown { label: 777 })
        );
    }
}
