//! 能力错误的公开类型、错误码及返回布局。

use core::mem::size_of;

use moana_std::{CapError as Error, CapResult as Result, ErrorCode, LookupError};

#[test]
fn typed_errors_preserve_their_code_and_details() {
    let cases = [
        (Error::InvalidArgument { index: u64::MAX }, ErrorCode::InvalidArgument),
        (Error::InvalidCapability { index: 3 }, ErrorCode::InvalidCapability),
        (Error::IllegalOperation, ErrorCode::IllegalOperation),
        (Error::OutOfRange { min: 0, max: u64::MAX }, ErrorCode::RangeError),
        (Error::Unaligned, ErrorCode::AlignmentError),
        (
            Error::FailedLookup { is_source: true, reason: LookupError::InvalidRoot },
            ErrorCode::FailedLookup,
        ),
        (Error::TruncatedMessage, ErrorCode::TruncatedMessage),
        (Error::DeleteFirst, ErrorCode::DeleteFirst),
        (Error::RevokeFirst, ErrorCode::RevokeFirst),
        (Error::NotEnoughMemory { remaining: u64::MAX }, ErrorCode::NotEnoughMemory),
    ];
    for (error, code) in cases {
        assert_eq!(error.code(), Some(code));
    }
    for error in [Error::RegisterCount, Error::InvalidReply, Error::Unknown { label: 777 }] {
        assert_eq!(error.code(), None);
    }
    let result: Result<()> = Err(Error::NotEnoughMemory { remaining: 4096 });
    assert!(matches!(result, Err(Error::NotEnoughMemory { remaining: 4096 })));
}

#[test]
fn lookup_details_keep_the_error_within_three_words() {
    assert!(size_of::<LookupError>() <= 2 * size_of::<u64>());
    assert!(size_of::<Error>() <= 3 * size_of::<u64>());
    assert!(size_of::<Result<()>>() <= 3 * size_of::<u64>());
    assert!(size_of::<Result<u64>>() <= 3 * size_of::<u64>());
}
