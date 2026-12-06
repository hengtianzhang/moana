//! 故障解码共用的消息头和字段检查。

use moa_uapi::{FaultLabel, MessageInfo};

/// 收到的消息与所选故障解码器不匹配的原因。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultDecodeError {
    /// 实际收到的 label 与所选故障种类不符。
    UnexpectedLabel(u64),
    /// 已交付或可读取的消息字不足。
    Truncated {
        /// 所需字数。
        expected: usize,
        /// 实际可读字数。
        actual: usize,
    },
    /// 消息包含多余字段或无效值。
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
