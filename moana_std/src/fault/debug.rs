//! 调试故障的用户态解码。

use moa_uapi::{
    Badge, BreakpointId, BreakpointType, Cap, Endpoint, FaultLabel, MessageInfo, Reply,
};

use super::{FaultDecodeError, message};
use crate::ipc;

/// 调试故障的详情。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DebugFault {
    /// 故障指令地址。
    pub pc: u64,
    /// 触发调试故障的类型。
    pub kind: BreakpointType,
    /// 触发地址。
    pub address: u64,
    /// 命中的断点 ID，无对应配置时为 [`BreakpointId::NONE`]。
    pub id: BreakpointId,
}

pub(super) fn payload(
    info: MessageInfo,
    mr0: u64,
    mr1: u64,
    mr2: u64,
    mr3: u64,
) -> Result<DebugFault, FaultDecodeError> {
    let count = message::words(info, FaultLabel::Debug)?;
    message::require(count, 4, 4)?;
    let kind = BreakpointType::try_from(mr1).ok_or(FaultDecodeError::InvalidPayload)?;
    Ok(DebugFault { pc: mr0, kind, address: mr2, id: BreakpointId::from(mr3) })
}

/// 从调试端点接收一次，返回端点 badge 和调试详情。
///
/// # Errors
///
/// 消息不符合调试故障协议时返回解码错误。接收已完成，调用方仍须管理回复关系。
///
/// # Safety
///
/// 端点、回复对象和 IPC buffer 须满足 [`ipc::recv_call4`] 的接收要求。
pub unsafe fn recv_fault_debug(
    ep: Cap<Endpoint>,
    reply: Cap<Reply>,
) -> Result<(Badge, DebugFault), FaultDecodeError> {
    // SAFETY: 调用方保证本次端点接收、回复对象和缓冲区满足接收要求。
    let (badge, info, mr0, mr1, mr2, mr3) = unsafe { ipc::recv_call4(ep.into(), reply) };
    Ok((badge, payload(info, mr0, mr1, mr2, mr3)?))
}

#[cfg(test)]
mod tests {
    use moa_uapi::{BreakpointId, BreakpointType, FaultLabel, MessageInfo};

    use super::{DebugFault, FaultDecodeError};

    #[test]
    fn debug_decodes_configured_and_unconfigured_breakpoints() {
        let info = MessageInfo::new(FaultLabel::Debug.value(), 4);
        let debug = super::payload(info, 27, 0, 28, 29).unwrap();
        assert_eq!(debug, DebugFault {
            pc: 27,
            kind: BreakpointType::Data,
            address: 28,
            id: BreakpointId::from(29),
        });
        let brk = super::payload(info, 28, BreakpointType::Instruction.value(), 28, 0).unwrap();
        assert_eq!(brk.kind, BreakpointType::Instruction);
        assert_eq!(brk.id, BreakpointId::NONE);
        assert_eq!(super::payload(info, 0, u64::MAX, 0, 0), Err(FaultDecodeError::InvalidPayload));
    }

    #[test]
    fn rejects_timeout_label() {
        let info = MessageInfo::new(FaultLabel::Timeout.value(), 2);
        assert_eq!(
            super::payload(info, 25, 26, 0, 0),
            Err(FaultDecodeError::UnexpectedLabel(FaultLabel::Timeout.value()))
        );
    }
}
