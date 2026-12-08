// SPDX-License-Identifier: Apache-2.0
//! 对象调用的错误消息。

use core::result;

use moa_uapi::{ErrorCode, LookupError};

/// 只保存本次错误所需的详情，回复时直接编码到接收现场。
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
                write_lookup_error(reason, write);
            },
        }
    }
}

/// 对象调用的返回值。
pub(crate) type Result<T> = result::Result<T, InvocationError>;

pub(crate) fn write_lookup_error(reason: &LookupError, mut write: impl FnMut(u64)) {
    match *reason {
        LookupError::InvalidRoot => write(1),
        LookupError::MissingCapability { bits_left } => {
            write(2);
            write(u64::from(bits_left));
        },
        LookupError::DepthMismatch { bits_left, required_bits } => {
            write(3);
            write(u64::from(bits_left));
            write(u64::from(required_bits));
        },
        LookupError::GuardMismatch { bits_left, guard_bits, guard } => {
            write(4);
            write(u64::from(bits_left));
            write(guard);
            write(u64::from(guard_bits));
        },
    }
}
