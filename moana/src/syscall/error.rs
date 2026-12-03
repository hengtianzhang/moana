// SPDX-License-Identifier: Apache-2.0
//! 对象调用的错误消息。

use moa_uapi::{ErrorCode, LookupFailure};

/// 对象调用失败及最多五个错误详情字。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct InvocationError {
    /// 回复消息的 label。
    pub(crate) code: ErrorCode,
    /// 错误详情；有效前缀由 `length` 指定。
    pub(crate) words: [u64; 5],
    /// 有效错误详情字数。
    pub(crate) length: usize,
}

impl InvocationError {
    /// 构造没有详情的错误。
    pub(crate) const fn new(code: ErrorCode) -> Self {
        Self { code, words: [0; 5], length: 0 }
    }

    /// 构造参数或能力错误，附带参数序号。
    pub(crate) const fn argument(code: ErrorCode, index: u64) -> Self {
        Self { code, words: [index, 0, 0, 0, 0], length: 1 }
    }

    /// 构造范围错误，上下界使用对应 UAPI 的单位。
    pub(crate) const fn range(min: u64, max: u64) -> Self {
        Self { code: ErrorCode::RangeError, words: [min, max, 0, 0, 0], length: 2 }
    }

    /// 编码 `CSpace` 寻址失败。
    pub(crate) const fn lookup(
        source: bool,
        failure: LookupFailure,
        remaining: u64,
        found: u64,
        guard_bits: u64,
    ) -> Self {
        let length = match failure {
            LookupFailure::InvalidRoot => 2,
            LookupFailure::MissingCapability => 3,
            LookupFailure::DepthMismatch => 4,
            LookupFailure::GuardMismatch => 5,
        };
        Self {
            code: ErrorCode::FailedLookup,
            words: [source as u64, failure.value(), remaining, found, guard_bits],
            length,
        }
    }
}
