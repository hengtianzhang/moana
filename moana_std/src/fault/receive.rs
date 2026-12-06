//! 从故障端点接收一条消息，并按标签解码。

use moa_uapi::{Badge, Cap, Endpoint, Fault, FaultLabel, MessageInfo, Reply};

use super::{DebugFault, FaultDecodeError, TimeoutFault, debug, message, timeout};
use crate::{cap, ipc};

/// 从端点接收一次，返回端点 badge 和对应种类的故障详情。
/// 需要 MR4 及后续消息字的故障从当前线程的 IPC buffer 读取。
///
/// # Errors
///
/// 标签未知、消息截断或字段无效时返回解码错误。
/// 接收已完成，调用方仍须管理回复关系。
///
/// # Safety
///
/// 端点、回复对象和 IPC buffer 须满足 [`ipc::recv_call4`] 的接收要求。
/// 长消息使用的 TLS 缓冲区指针须与当前线程的内核绑定一致，
/// 缓冲区须已初始化，且在解码完成前可读并由当前线程独占。
pub unsafe fn recv_fault(
    ep: Cap<Endpoint>,
    reply: Cap<Reply>,
) -> Result<(Badge, Fault), FaultDecodeError> {
    // SAFETY: 调用方保证端点、回复对象及接收缓冲区满足本次接收要求。
    let (badge, info, mr0, mr1, mr2, mr3) = unsafe { ipc::recv_call4(ep.into(), reply) };
    let tail = if info.nr_mrs() > 4 {
        // SAFETY: 接收已完成，非空指针指向本线程已初始化且独占的接收缓冲区。
        unsafe { ipc::ipc_buffer().as_ref() }.map_or(&[][..], |buffer| &buffer.msg[4..])
    } else {
        &[]
    };
    Ok((badge, decode_fault(info, mr0, mr1, mr2, mr3, tail)?))
}

/// 将已接收的一条故障消息解析为可独立保存的详情。
///
/// 共用端点时，先按约定的 badge 确认消息来自故障端点能力，
/// 再传入本次接收的消息头和 MR0–MR3。
/// `tail` 从 MR4 起算，短消息传 `&[]`，长消息可借用本次接收的 IPC buffer 的 `msg[4..]`。
/// 在下次 IPC 覆盖这些消息字前完成解析，或传入已保存的消息字。
///
/// # Errors
///
/// 标签未知、消息字不足或字段不符合故障协议时返回错误。
pub fn decode_fault(
    info: MessageInfo,
    mr0: u64,
    mr1: u64,
    mr2: u64,
    mr3: u64,
    tail: &[u64],
) -> Result<Fault, FaultDecodeError> {
    let label = FaultLabel::try_from(info.label())
        .ok_or(FaultDecodeError::UnexpectedLabel(info.label()))?;
    match label {
        FaultLabel::Capability => {
            let count = message::words(info, label)?;
            if count < 4 {
                return Err(FaultDecodeError::Truncated { expected: 4, actual: count });
            }
            let words = cap::lookup_words(mr3).ok_or(FaultDecodeError::InvalidPayload)?;
            message::require(count, 3 + words, 4 + tail.len())?;
            let reason = cap::decode_lookup(
                mr3,
                if words >= 2 { tail[0] } else { 0 },
                if words >= 3 { tail[1] } else { 0 },
                || tail[2],
            )
            .ok_or(FaultDecodeError::InvalidPayload)?;
            Ok(Fault::Capability { pc: mr0, address: mr1, receive: message::flag(mr2)?, reason })
        },
        FaultLabel::UnknownSyscall => {
            message::require(message::words(info, label)?, 11, 4 + tail.len())?;
            Ok(Fault::UnknownSyscall {
                args: [mr0, mr1, mr2, mr3, tail[0], tail[1], tail[2], tail[3]],
                number: tail[4],
                pc: tail[5],
                sp: tail[6],
            })
        },
        FaultLabel::UserException => {
            message::require(message::words(info, label)?, 4, 4)?;
            Ok(Fault::UserException { pc: mr0, sp: mr1, spsr: mr2, esr: mr3 })
        },
        FaultLabel::Timeout => {
            let TimeoutFault { badge, consumed_ns } = timeout::payload(info, mr0, mr1)?;
            Ok(Fault::Timeout { badge, consumed_ns })
        },
        FaultLabel::Debug => {
            let DebugFault { pc, kind, address, id } = debug::payload(info, mr0, mr1, mr2, mr3)?;
            Ok(Fault::Debug { pc, kind, address, id })
        },
        FaultLabel::Vm => {
            message::require(message::words(info, label)?, 4, 4)?;
            Ok(Fault::Vm { pc: mr0, address: mr1, esr: mr2, instruction: message::flag(mr3)? })
        },
    }
}
