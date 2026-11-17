//! 能力调用的语义错误，详情按值返回，不借用 IPC buffer。
//!
//! 对象调用复用本模块的 [`Result`]，TLS 初始化使用独立的错误类型。
//! 失败时按错误码解码对应详情；成功结果由各操作直接提取，不写回缓冲区前四槽。
//! 错误独立于缓冲区，可跨越后续调用保存；查找详情由 [`LookupError`] 表达。

use core::fmt::Display;
use core::{error, fmt, result};

pub use moa_uapi::ErrorCode;
use moa_uapi::{IpcBuffer, LookupFailure, MessageInfo};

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
    /// 输入的寄存器数量超过上下文容量。
    RegisterCount,
    /// 回复缺少所需字段，或字段编码不符合该结果类型。
    InvalidReply,
    /// 未定义的错误码，其消息字不作语义解释。
    Unknown {
        /// 回复的原始 label。
        label: u64,
    },
}

impl Error {
    /// 对应的内核错误码；本地错误和未知错误码返回 `None`。
    pub const fn code(self) -> Option<ErrorCode> {
        match self {
            Self::InvalidArgument { .. } => Some(ErrorCode::InvalidArgument),
            Self::InvalidCapability { .. } => Some(ErrorCode::InvalidCapability),
            Self::IllegalOperation => Some(ErrorCode::IllegalOperation),
            Self::OutOfRange { .. } => Some(ErrorCode::RangeError),
            Self::Unaligned => Some(ErrorCode::AlignmentError),
            Self::FailedLookup { .. } => Some(ErrorCode::FailedLookup),
            Self::TruncatedMessage => Some(ErrorCode::TruncatedMessage),
            Self::DeleteFirst => Some(ErrorCode::DeleteFirst),
            Self::RevokeFirst => Some(ErrorCode::RevokeFirst),
            Self::NotEnoughMemory { .. } => Some(ErrorCode::NotEnoughMemory),
            Self::RegisterCount | Self::InvalidReply | Self::Unknown { .. } => None,
        }
    }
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
            Self::RegisterCount => f.write_str("register count exceeds context capacity"),
            Self::InvalidReply => f.write_str("invalid object reply"),
            Self::Unknown { label } => write!(f, "unknown object error {label}"),
        }
    }
}

impl error::Error for Error {}

/// 用户态能力调用的结果，成功值由具体方法定义。
pub type Result<T> = result::Result<T, Error>;

/// 无成功数据的对象调用仅检查 label，失败时解码对应的错误详情。
///
/// # Safety
///
/// ptr 须满足 [`decode_error`] 的缓冲区读取要求；成功时不访问缓冲区。
#[inline(always)]
pub(super) unsafe fn decode_status(
    ptr: *const IpcBuffer,
    info: MessageInfo,
    mr0: u64,
    mr1: u64,
    mr2: u64,
    mr3: u64,
) -> Result<()> {
    if info.label() == 0 {
        Ok(())
    } else {
        // SAFETY: 查找错误可能读取 MR4，调用者保证缓冲区的读取条件。
        unsafe { decode_error(ptr, info, mr0, mr1, mr2, mr3) }
    }
}

/// 只在失败分支按错误码提取所需字段，不写回寄存器消息字。
///
/// # Safety
///
/// `GuardMismatch` 的五字回复要求 ptr 指向有效、已初始化且无并发写入的 IPC buffer。
/// 其他错误不解引用 ptr；内核必须已完成回复写入。
#[cold]
#[inline(never)]
pub(super) unsafe fn decode_error<T>(
    ptr: *const IpcBuffer,
    info: MessageInfo,
    mr0: u64,
    mr1: u64,
    mr2: u64,
    mr3: u64,
) -> Result<T> {
    // 直接返回调用方的 Result 布局，使大结果的失败分支也可尾调用。
    // SAFETY: 缓冲区的读取要求由调用者保证。
    Err(unsafe { error_from_reply(ptr, info, mr0, mr1, mr2, mr3) })
}

#[inline(always)]
unsafe fn error_from_reply(
    ptr: *const IpcBuffer,
    info: MessageInfo,
    mr0: u64,
    mr1: u64,
    mr2: u64,
    mr3: u64,
) -> Error {
    let count = info.nr_mrs();
    match ErrorCode::try_from(info.label()) {
        Some(ErrorCode::InvalidArgument) if count >= 1 => Error::InvalidArgument { index: mr0 },
        Some(ErrorCode::InvalidCapability) if count >= 1 => Error::InvalidCapability { index: mr0 },
        Some(ErrorCode::IllegalOperation) => Error::IllegalOperation,
        Some(ErrorCode::RangeError) if count >= 2 => Error::OutOfRange { min: mr0, max: mr1 },
        Some(ErrorCode::AlignmentError) => Error::Unaligned,
        Some(ErrorCode::FailedLookup) if count >= 2 => {
            // SAFETY: 调用者保证五字回复所需的缓冲区有效，其他情况不访问内存。
            match unsafe { decode_lookup(ptr, count, mr1, mr2, mr3) } {
                Some(reason) => Error::FailedLookup { is_source: mr0 != 0, reason },
                None => Error::InvalidReply,
            }
        },
        Some(ErrorCode::TruncatedMessage) => Error::TruncatedMessage,
        Some(ErrorCode::DeleteFirst) => Error::DeleteFirst,
        Some(ErrorCode::RevokeFirst) => Error::RevokeFirst,
        Some(ErrorCode::NotEnoughMemory) if count >= 1 => Error::NotEnoughMemory { remaining: mr0 },
        None => Error::Unknown { label: info.label() },
        _ => Error::InvalidReply,
    }
}

#[inline(always)]
fn lookup_bits(value: u64) -> Option<u8> {
    match u8::try_from(value) {
        Ok(bits @ 0..=64) => Some(bits),
        _ => None,
    }
}

#[inline(always)]
unsafe fn decode_lookup(
    ptr: *const IpcBuffer,
    count: u64,
    kind: u64,
    bits_left: u64,
    detail: u64,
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
            // SAFETY: 五字回复含 MR4，调用者保证缓冲区有效且已完成内核写入。
            let bits_found = lookup_bits(unsafe { (*ptr).mr(4) })?;
            Some(LookupError::GuardMismatch { bits_left, bits_found, guard: detail })
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use core::mem::MaybeUninit;
    use core::ptr;

    use moa_uapi::{ErrorCode, IpcBuffer, LookupFailure, MessageInfo};

    use super::{Error, LookupError, error_from_reply};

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
            (ErrorCode::DeleteFirst, 0, 91, 92, Error::DeleteFirst),
            (ErrorCode::RevokeFirst, 0, 91, 92, Error::RevokeFirst),
        ] {
            let info = MessageInfo::new(code.value(), 0, 0, count);
            // SAFETY: 这些错误的全部详情位于寄存器中，解码不访问 ptr。
            let error = unsafe { error_from_reply(ptr::null(), info, mr0, mr1, 93, 94) };
            assert_eq!(error, expected);
        }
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
                // SAFETY: 这些查找详情不使用 MR4，无需缓冲区。
                let error = unsafe {
                    error_from_reply(
                        ptr::null(),
                        info,
                        u64::from(is_source),
                        kind.value(),
                        mr2,
                        mr3,
                    )
                };
                assert_eq!(error, Error::FailedLookup { is_source, reason });
            }
        }
    }

    #[test]
    fn guard_detail_is_owned_and_decoding_never_changes_the_buffer() {
        let mut storage = MaybeUninit::<IpcBuffer>::uninit();
        // SAFETY: 局部存储具有正确容量和对齐，且独占访问。
        let buffer = unsafe { IpcBuffer::init(storage.as_mut_ptr()) };
        buffer.msg.fill(73);
        buffer.msg[4] = 64;
        let before = buffer.msg;
        let info = MessageInfo::new(ErrorCode::FailedLookup.value(), 0, 0, 5);
        // SAFETY: 五字回复含有效的 MR4；整个缓冲区已初始化且独占。
        let error = unsafe {
            error_from_reply(buffer, info, 0, LookupFailure::GuardMismatch.value(), 64, u64::MAX)
        };
        assert_eq!(buffer.msg, before);
        buffer.msg.fill(0);
        assert_eq!(error, Error::FailedLookup {
            is_source: false,
            reason: LookupError::GuardMismatch { bits_left: 64, bits_found: 64, guard: u64::MAX },
        });
        for bits_found in [65, 256, u64::MAX] {
            buffer.msg[4] = bits_found;
            // SAFETY: 缓冲区仍有效，错误的位数值不会影响 MR4 的读取范围。
            let error = unsafe {
                error_from_reply(buffer, info, 0, LookupFailure::GuardMismatch.value(), 64, 0)
            };
            assert_eq!(error, Error::InvalidReply);
            assert_eq!(buffer.msg[4], bits_found);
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
            // SAFETY: 所有用例都不含五字 guard 回复，不解引用指针。
            let error = unsafe { error_from_reply(ptr::null(), info, mr0, mr1, mr2, mr3) };
            assert_eq!(error, Error::InvalidReply);
        }
        let info = MessageInfo::new(777, 0, 0, 0);
        // SAFETY: 未定义的错误码不解释消息字，也不访问缓冲区。
        assert_eq!(unsafe { error_from_reply(ptr::null(), info, 0, 0, 0, 0) }, Error::Unknown {
            label: 777
        });
    }
}
