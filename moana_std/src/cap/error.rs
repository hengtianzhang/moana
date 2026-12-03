//! 能力调用的语义错误，详情按值返回，不借用 IPC buffer。
//!
//! 对象调用复用本模块的 [`Result`]，TLS 初始化使用独立的错误类型。
//! 失败时按错误码解码对应详情；成功结果由各操作直接提取，不写回缓冲区前四槽。
//! 错误独立于缓冲区，可跨越后续调用保存；查找详情由 [`LookupError`] 表达。

use core::fmt::Display;
use core::{error, fmt, result};

pub use moa_uapi::ErrorCode;
use moa_uapi::{LookupFailure, MessageInfo};

use crate::ipc::ipc_buffer;

/// 能力查找失败的具体原因，编码见 [`LookupFailure`]。
///
/// 位数在解码时检查为 0–64，以紧凑类型保存；guard 保留完整的 64 位值。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LookupError {
    /// 查找根不是有效的 `CNode`。
    InvalidRoot,
    /// 查找路径中的能力缺失。
    MissingCapability {
        /// 尚未解析的位数。
        bits_left: u8,
    },
    /// 当前层的位数与指定的查找深度不匹配。
    DepthMismatch {
        /// 尚未解析的位数。
        bits_left: u8,
        /// 当前层需要的位数。
        bits_found: u8,
    },
    /// 地址中的 guard 与能力的 guard 不匹配。
    GuardMismatch {
        /// 尚未解析的位数。
        bits_left: u8,
        /// 能力中的 guard 位数。
        bits_found: u8,
        /// 能力中的 guard 值。
        guard: u64,
    },
}

/// 能力调用失败，携带该错误对应的完整语义详情。
///
/// 错误不依赖 IPC buffer 的后续内容；无分配，可在下一次调用后继续使用。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// 参数无效。
    InvalidArgument {
        /// 参数序号。
        index: u64,
    },
    /// 能力不适用于该操作。
    InvalidCapability {
        /// 能力参数序号。
        index: u64,
    },
    /// 对象不支持该操作，或当前状态不允许执行。
    IllegalOperation,
    /// 参数超出允许范围。
    OutOfRange {
        /// 允许的下限。
        min: u64,
        /// 允许的上限。
        max: u64,
    },
    /// 地址或范围未满足对齐要求。
    Unaligned,
    /// 对象方法内部的能力查找失败。
    FailedLookup {
        /// true 表示查找源，false 表示查找目标。
        is_source: bool,
        /// 具体查找失败原因。
        reason: LookupError,
    },
    /// 请求缺少消息字或附带能力。
    TruncatedMessage,
    /// 目标位置已有对象或能力，须先删除。
    DeleteFirst,
    /// 仍有派生能力，须先撤销。
    RevokeFirst,
    /// 可用内存不足。
    NotEnoughMemory {
        /// 剩余字节数。
        remaining: u64,
    },
    /// 资源当前状态不允许执行该操作，状态改变后可重试。
    ResourceBusy,
    /// 输入的寄存器数量不符合该操作的要求。
    RegisterCount,
    /// 回复缺少所需字段，或字段编码不符合该结果类型。
    InvalidReply,
    /// 未定义的错误码，其消息字不作语义解释。
    Unknown {
        /// 回复的原始 label。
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
            Self::RegisterCount => f.write_str("invalid register count"),
            Self::InvalidReply => f.write_str("invalid object reply"),
            Self::Unknown { label } => write!(f, "unknown object error {label}"),
        }
    }
}

impl error::Error for Error {}

/// 用户态能力调用的结果，成功值由具体方法定义。
pub type Result<T> = result::Result<T, Error>;

/// 检查回复状态，按实参中的 MR 数量选择错误解码。
///
/// 可用 `=>` 指定成功结果，省略时返回 `Ok(())`。
/// 传入四个 MR 时，调用者须满足 [`decode_error4`] 对 IPC buffer 的要求。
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

/// 只在失败分支按错误码提取所需字段，不写回寄存器消息字。
///
/// # Safety
///
/// `GuardMismatch` 的五字回复要求当前线程的 IPC buffer 有效且无并发写入。
/// 内核须已完成回复写入，缓冲区的 MR4 须已初始化。
#[cold]
#[inline(never)]
pub(super) unsafe fn decode_error4<T>(
    info: MessageInfo,
    mr0: u64,
    mr1: u64,
    mr2: u64,
    mr3: u64,
) -> Result<T> {
    // 直接返回调用方的 Result 布局，使大结果的失败分支也可尾调用。
    Err(error_from_status(info, |code| {
        let count = info.nr_mrs();
        match code {
            ErrorCode::FailedLookup if count >= 2 => {
                let reason = decode_lookup(count, mr1, mr2, mr3, || {
                    // SAFETY: 仅五字 guard 回复读取 MR4，调用者保证缓冲区有效。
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

#[inline(always)]
fn decode_lookup(
    count: u64,
    kind: u64,
    bits_left: u64,
    detail: u64,
    mr4: impl FnOnce() -> u64,
) -> Option<LookupError> {
    match LookupFailure::try_from(kind) {
        Some(LookupFailure::InvalidRoot) => Some(LookupError::InvalidRoot),
        Some(LookupFailure::MissingCapability) if count >= 3 => {
            Some(LookupError::MissingCapability { bits_left: lookup_bits(bits_left)? })
        },
        Some(LookupFailure::DepthMismatch) if count >= 4 => Some(LookupError::DepthMismatch {
            bits_left: lookup_bits(bits_left)?,
            bits_found: lookup_bits(detail)?,
        }),
        Some(LookupFailure::GuardMismatch) if count >= 5 => {
            let bits_left = lookup_bits(bits_left)?;
            let bits_found = lookup_bits(mr4())?;
            Some(LookupError::GuardMismatch { bits_left, bits_found, guard: detail })
        },
        _ => None,
    }
}

#[inline(always)]
fn lookup_bits(value: u64) -> Option<u8> {
    match u8::try_from(value) {
        Ok(bits @ 0..=64) => Some(bits),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use core::mem::MaybeUninit;

    use moa_uapi::{ErrorCode, IpcBuffer, LookupFailure, MessageInfo};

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
            let info = MessageInfo::new(code.value(), 0, 0, count);
            // SAFETY: 这些错误只用寄存器消息字。
            let result = unsafe { decode_error4::<()>(info, mr0, mr1, 93, 94) };
            assert_eq!(result, Err(expected));
        }
    }

    #[test]
    fn status_decodes_only_the_retained_message_words() {
        let success = MessageInfo::new(ErrorCode::NoError.value(), 0, 0, 0);
        assert_eq!(decode_status!(success), Ok(()));
        assert_eq!(decode_status!(success => Ok(7)), Ok(7));

        let illegal_operation = MessageInfo::new(ErrorCode::IllegalOperation.value(), 0, 0, 0);
        assert_eq!(decode_status!(illegal_operation), Err(Error::IllegalOperation));

        let invalid_capability = MessageInfo::new(ErrorCode::InvalidCapability.value(), 0, 0, 1);
        assert_eq!(decode_status!(invalid_capability), Err(Error::InvalidReply));
        assert_eq!(
            decode_status!(invalid_capability, 7),
            Err(Error::InvalidCapability { index: 7 })
        );
        assert_eq!(
            decode_status!(invalid_capability, 0 => Ok(7)),
            Err(Error::InvalidCapability { index: 0 })
        );

        let range_error = MessageInfo::new(ErrorCode::RangeError.value(), 0, 0, 2);
        assert_eq!(decode_status!(range_error, 1 => Ok(0u64)), Err(Error::InvalidReply));
        assert_eq!(
            decode_status!(range_error, 1, 64 => Ok(0u64)),
            Err(Error::OutOfRange { min: 1, max: 64 })
        );
        let truncated_range = MessageInfo::new(ErrorCode::RangeError.value(), 0, 0, 1);
        assert_eq!(decode_status!(truncated_range, 1, 64), Err(Error::InvalidReply));

        let failed_lookup = MessageInfo::new(ErrorCode::FailedLookup.value(), 0, 0, 4);
        let kind = LookupFailure::DepthMismatch.value();
        assert_eq!(decode_status!(failed_lookup, 0, kind), Err(Error::InvalidReply));
        // SAFETY: 深度不匹配的回复只使用寄存器中的四个字。
        assert_eq!(
            unsafe { decode_status!(failed_lookup, 0, kind, 3, 9) },
            Err(Error::FailedLookup {
                is_source: false,
                reason: LookupError::DepthMismatch { bits_left: 3, bits_found: 9 },
            })
        );
    }

    #[test]
    fn lookup_reasons_use_only_their_declared_registers() {
        for (kind, count, mr2, mr3, reason) in [
            (LookupFailure::InvalidRoot, 2, 91, 92, LookupError::InvalidRoot),
            (LookupFailure::MissingCapability, 3, 64, 92, LookupError::MissingCapability {
                bits_left: 64,
            }),
            (LookupFailure::DepthMismatch, 4, 3, 9, LookupError::DepthMismatch {
                bits_left: 3,
                bits_found: 9,
            }),
        ] {
            for is_source in [false, true] {
                let info = MessageInfo::new(ErrorCode::FailedLookup.value(), 0, 0, count);
                // SAFETY: 这些查找错误只用寄存器消息字。
                let result = unsafe {
                    decode_error4::<()>(info, u64::from(is_source), kind.value(), mr2, mr3)
                };
                assert_eq!(result, Err(Error::FailedLookup { is_source, reason }));
            }
        }
    }

    #[test]
    fn guard_detail_is_owned_and_decoding_never_changes_the_buffer() {
        let mut storage = MaybeUninit::<IpcBuffer>::uninit();
        // SAFETY: 局部存储具有正确容量和对齐，且独占访问。
        let buffer = unsafe { IpcBuffer::init(storage.as_mut_ptr()) };
        buffer.msg.fill(73);
        buffer.set_mr(4, 64);
        let before = buffer.msg;
        let kind = LookupFailure::GuardMismatch.value();
        let reason = decode_lookup(5, kind, 64, u64::MAX, || buffer.mr(4));
        assert_eq!(buffer.msg, before);
        buffer.msg.fill(0);
        assert_eq!(
            reason,
            Some(LookupError::GuardMismatch { bits_left: 64, bits_found: 64, guard: u64::MAX })
        );
        for bits_found in [65, 256, u64::MAX] {
            buffer.set_mr(4, bits_found);
            assert_eq!(decode_lookup(5, kind, 64, 0, || buffer.mr(4)), None);
            assert_eq!(buffer.mr(4), bits_found);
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
            (ErrorCode::FailedLookup, 1, 0, LookupFailure::InvalidRoot.value(), 0, 0),
            (ErrorCode::FailedLookup, 2, 0, LookupFailure::MissingCapability.value(), 0, 0),
            (ErrorCode::FailedLookup, 3, 0, LookupFailure::DepthMismatch.value(), 0, 0),
            (ErrorCode::FailedLookup, 4, 0, LookupFailure::GuardMismatch.value(), 0, 0),
            (ErrorCode::FailedLookup, 3, 0, LookupFailure::MissingCapability.value(), 65, 0),
            (ErrorCode::FailedLookup, 3, 0, LookupFailure::MissingCapability.value(), 256, 0),
            (ErrorCode::FailedLookup, 4, 0, LookupFailure::DepthMismatch.value(), 0, u64::MAX),
            (ErrorCode::FailedLookup, 2, 0, 777, 0, 0),
        ] {
            let info = MessageInfo::new(code.value(), 0, 0, count);
            // SAFETY: 消息头中的长度均不足五字，解码不会读取 MR4。
            let result = unsafe { decode_error4::<()>(info, mr0, mr1, mr2, mr3) };
            assert_eq!(result, Err(Error::InvalidReply));
        }
        let info = MessageInfo::new(777, 0, 0, 0);
        // SAFETY: 未知错误码无需读取缓冲区。
        assert_eq!(
            unsafe { decode_error4::<()>(info, 0, 0, 0, 0) },
            Err(Error::Unknown { label: 777 })
        );
    }
}
