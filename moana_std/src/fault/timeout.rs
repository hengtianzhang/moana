//! 预算超时故障的用户态解码。

use moa_time::TimeNs;
use moa_uapi::{Badge, Cap, Endpoint, FaultLabel, MessageInfo, Reply};

use super::{FaultDecodeError, message};
use crate::ipc;

/// 预算超时故障的详情。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimeoutFault {
    /// 调度上下文配置的 badge。
    pub badge: u64,
    /// 已消耗的预算时间。
    pub consumed_ns: TimeNs,
}

pub(super) fn payload(
    info: MessageInfo,
    mr0: u64,
    mr1: u64,
) -> Result<TimeoutFault, FaultDecodeError> {
    let count = message::words(info, FaultLabel::Timeout)?;
    message::require(count, 2, 2)?;
    Ok(TimeoutFault { badge: mr0, consumed_ns: TimeNs::from(mr1) })
}

/// 从超时端点接收一次，返回端点 badge 和预算超时详情。
/// [`TimeoutFault::badge`] 是调度上下文配置的 badge。
///
/// # Errors
///
/// 消息不符合超时故障协议时返回解码错误。接收已完成，调用方仍须管理回复关系。
///
/// # Safety
///
/// 端点、回复对象和 IPC buffer 须满足 [`ipc::recv_call2`] 的接收要求。
pub unsafe fn recv_fault_timeout(
    ep: Cap<Endpoint>,
    reply: Cap<Reply>,
) -> Result<(Badge, TimeoutFault), FaultDecodeError> {
    // SAFETY: 调用方保证本次端点接收、回复对象和缓冲区满足接收要求。
    let (badge, info, mr0, mr1) = unsafe { ipc::recv_call2(ep.into(), reply) };
    Ok((badge, payload(info, mr0, mr1)?))
}

#[cfg(test)]
mod tests {
    use moa_time::TimeNs;
    use moa_uapi::{FaultLabel, MessageInfo};

    use super::FaultDecodeError;

    #[test]
    fn timeout_uses_only_two_registers() {
        let info = MessageInfo::new(FaultLabel::Timeout.value(), 2);
        let timeout = super::payload(info, 25, 26).unwrap();
        assert_eq!(timeout.badge, 25);
        assert_eq!(timeout.consumed_ns, TimeNs::from(26));
    }

    #[test]
    fn decoders_reject_truncated_messages_and_extra_fields() {
        let label = FaultLabel::Timeout.value();
        assert_eq!(
            super::payload(MessageInfo::new(label, 1), 0, 0),
            Err(FaultDecodeError::Truncated { expected: 2, actual: 1 })
        );
        for info in [
            MessageInfo::new(label, 3),
            MessageInfo::with_caps(label, 1, 2),
            MessageInfo::received(label, 1, 0, 2),
        ] {
            assert_eq!(super::payload(info, 0, 0), Err(FaultDecodeError::InvalidPayload));
        }
    }
}
