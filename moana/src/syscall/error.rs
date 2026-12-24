// SPDX-License-Identifier: Apache-2.0
//! Error message for object invocation.

use core::result;

use moa_uapi::{ErrorCode, LookupError};

/// Save only the details necessary for the current error, and directly encode them into the
/// received context.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InvocationError {
    Simple(ErrorCode),
    Argument(ErrorCode, u64),
    Range { min: u64, max: u64 },
    Lookup { source: bool, reason: LookupError },
}

impl InvocationError {
    pub(crate) const fn new(code: ErrorCode) -> Self {
        Self::Simple(code)
    }

    pub(crate) const fn argument(code: ErrorCode, index: u64) -> Self {
        Self::Argument(code, index)
    }

    pub(crate) const fn range(min: u64, max: u64) -> Self {
        Self::Range { min, max }
    }

    pub(crate) const fn code(&self) -> ErrorCode {
        match self {
            Self::Simple(code) | Self::Argument(code, _) => *code,
            Self::Range { .. } => ErrorCode::RangeError,
            Self::Lookup { .. } => ErrorCode::FailedLookup,
        }
    }

    pub(super) fn encode(&self, mut write: impl FnMut(u64)) {
        match self {
            Self::Simple(_) => {},
            Self::Argument(_, index) => write(*index),
            Self::Range { min, max } => {
                write(*min);
                write(*max);
            },
            Self::Lookup { source, reason } => {
                write(u64::from(*source));
                write_lookup_error(reason, |code, details| {
                    write(code);
                    for &word in details {
                        write(word);
                    }
                });
            },
        }
    }
}

/// Return value of object call.
pub(crate) type Result<T> = result::Result<T, InvocationError>;

pub(crate) const fn invalid_cap(index: u64) -> InvocationError {
    InvocationError::argument(ErrorCode::InvalidCapability, index)
}

pub(crate) fn failed_lookup(bits: u32) -> InvocationError {
    let bits_left = bits.truncate();
    InvocationError::Lookup { source: false, reason: LookupError::MissingCapability { bits_left } }
}

pub(crate) fn write_lookup_error(reason: &LookupError, write: impl FnOnce(u64, &[u64])) {
    match *reason {
        LookupError::InvalidRoot => write(1, &[]),
        LookupError::MissingCapability { bits_left } => write(2, &[u64::from(bits_left)]),
        LookupError::DepthMismatch { bits_left, required_bits } => {
            write(3, &[u64::from(bits_left), u64::from(required_bits)]);
        },
        LookupError::GuardMismatch { bits_left, guard_bits, guard } => {
            write(4, &[u64::from(bits_left), guard, u64::from(guard_bits)]);
        },
    }
}
