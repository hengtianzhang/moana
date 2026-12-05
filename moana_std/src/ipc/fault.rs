//! 接收内核发送到故障端点的消息。

use core::array;

use moa_time::TimeNs;
use moa_uapi::{
    Badge, BreakpointId, BreakpointType, Cap, Endpoint, Fault, FaultLabel, MessageInfo, Reply,
};

use super::{IpcBuffer, ipc_buffer, recv_call4};
use crate::cap::{decode_lookup, lookup_words};

const MAX_FAULT_MRS: usize = 11;

/// 无法从 IPC 消息得到完整故障详情的原因。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultDecodeError {
    /// 标签没有对应的故障类型。
    UnknownLabel(u64),
    /// 消息或读取方提供的消息字不足。
    Truncated {
        /// 所需字数。
        expected: usize,
        /// 实际可读字数。
        actual: usize,
    },
    /// 消息头或字段值不符合故障协议。
    InvalidPayload,
}

/// 等待故障，返回发送端点的 badge 及故障详情，并在 `reply` 中保存回复关系。
///
/// # Errors
///
/// 消息截断或不符合故障 ABI 时返回解码错误。接收已发生，回复关系仍由调用方管理。
///
/// # Safety
///
/// `endpoint` 须为接收故障的端点，`reply` 须可用于保存本次回复关系。
/// IPC buffer 的映射和借用须满足 [`recv_call4`] 的要求。
pub unsafe fn recv_fault(
    endpoint: Cap<Endpoint>,
    reply: Cap<Reply>,
) -> Result<(Badge, Fault), FaultDecodeError> {
    // SAFETY: 调用方保证端点、回复对象和 IPC buffer 满足接收要求。
    let (badge, info, mr0, mr1, mr2, mr3) = unsafe { recv_call4(endpoint.into(), reply) };
    let pointer = ipc_buffer();
    let available = if pointer.is_null() { 4 } else { MAX_FAULT_MRS };
    decode_fault(info, available, |index| match index {
        0 => mr0,
        1 => mr1,
        2 => mr2,
        3 => mr3,
        // SAFETY: 解码器已校验字数，仅在后备缓冲区存在时才会读取尾部。
        _ => unsafe { IpcBuffer::from_ptr(pointer).mr(index) },
    })
    .map(|fault| (badge, fault))
}

fn decode_fault(
    info: MessageInfo,
    available: usize,
    read: impl Fn(usize) -> u64,
) -> Result<Fault, FaultDecodeError> {
    let label =
        FaultLabel::try_from(info.label()).ok_or(FaultDecodeError::UnknownLabel(info.label()))?;
    let count = usize::try_from(info.nr_mrs()).map_err(|_| FaultDecodeError::InvalidPayload)?;
    if count > MAX_FAULT_MRS || info.extra_caps() != 0 || info.caps_unwrapped() != 0 {
        return Err(FaultDecodeError::InvalidPayload);
    }
    let actual = count.min(available);
    let require = |expected| {
        if count > expected {
            Err(FaultDecodeError::InvalidPayload)
        } else if actual < expected {
            Err(FaultDecodeError::Truncated { expected, actual })
        } else {
            Ok(())
        }
    };
    match label {
        FaultLabel::Capability => {
            if actual < 4 {
                return Err(FaultDecodeError::Truncated { expected: 4, actual });
            }
            let kind = read(3);
            let length = lookup_words(kind).ok_or(FaultDecodeError::InvalidPayload)?;
            require(3 + length)?;
            let reason = decode_lookup(
                length,
                kind,
                if length >= 2 { read(4) } else { 0 },
                if length >= 3 { read(5) } else { 0 },
                || read(6),
            )
            .ok_or(FaultDecodeError::InvalidPayload)?;
            Ok(Fault::Capability {
                pc: read(0),
                address: read(1),
                receive: decode_flag(read(2))?,
                reason,
            })
        },
        FaultLabel::UnknownSyscall => {
            require(11)?;
            Ok(Fault::UnknownSyscall {
                args: array::from_fn(&read),
                number: read(8),
                pc: read(9),
                sp: read(10),
            })
        },
        FaultLabel::UserException => {
            require(4)?;
            Ok(Fault::UserException { pc: read(0), sp: read(1), spsr: read(2), esr: read(3) })
        },
        FaultLabel::Timeout => {
            require(2)?;
            Ok(Fault::Timeout { badge: read(0), consumed_ns: TimeNs::from(read(1)) })
        },
        FaultLabel::Debug => {
            require(4)?;
            let kind = BreakpointType::try_from(read(1)).ok_or(FaultDecodeError::InvalidPayload)?;
            Ok(Fault::Debug {
                pc: read(0),
                kind,
                address: read(2),
                id: BreakpointId::from(read(3)),
            })
        },
        FaultLabel::Vm => {
            require(4)?;
            Ok(Fault::Vm {
                pc: read(0),
                address: read(1),
                esr: read(2),
                instruction: decode_flag(read(3))?,
            })
        },
    }
}

const fn decode_flag(word: u64) -> Result<bool, FaultDecodeError> {
    match word {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(FaultDecodeError::InvalidPayload),
    }
}

#[cfg(test)]
mod tests {
    use moa_time::TimeNs;
    use moa_uapi::{BreakpointId, BreakpointType, Fault, FaultLabel, LookupError, MessageInfo};

    use super::{FaultDecodeError, decode_fault};

    #[test]
    fn fault_wire_words_decode() {
        for (fault, label, expected) in [
            (
                Fault::Capability {
                    pc: 1,
                    address: 2,
                    receive: false,
                    reason: LookupError::InvalidRoot,
                },
                FaultLabel::Capability,
                &[1, 2, 0, 1][..],
            ),
            (
                Fault::Capability {
                    pc: 1,
                    address: 2,
                    receive: true,
                    reason: LookupError::MissingCapability { bits_left: 63 },
                },
                FaultLabel::Capability,
                &[1, 2, 1, 2, 63][..],
            ),
            (
                Fault::Capability {
                    pc: 1,
                    address: 2,
                    receive: true,
                    reason: LookupError::DepthMismatch { bits_left: 63, required_bits: 64 },
                },
                FaultLabel::Capability,
                &[1, 2, 1, 3, 63, 64][..],
            ),
            (
                Fault::Capability {
                    pc: 1,
                    address: 2,
                    receive: true,
                    reason: LookupError::GuardMismatch {
                        bits_left: 64,
                        guard_bits: 5,
                        guard: u64::MAX,
                    },
                },
                FaultLabel::Capability,
                &[1, 2, 1, 4, 64, u64::MAX, 5][..],
            ),
            (
                Fault::UnknownSyscall {
                    args: [10, 11, 12, 13, 14, 15, 16, 17],
                    number: 18,
                    pc: 19,
                    sp: 20,
                },
                FaultLabel::UnknownSyscall,
                &[10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20][..],
            ),
            (
                Fault::UserException { pc: 21, sp: 22, spsr: 23, esr: 24 },
                FaultLabel::UserException,
                &[21, 22, 23, 24][..],
            ),
            (
                Fault::Timeout { badge: 25, consumed_ns: TimeNs::from(26) },
                FaultLabel::Timeout,
                &[25, 26][..],
            ),
            (
                Fault::Debug {
                    pc: 27,
                    kind: BreakpointType::Data,
                    address: 28,
                    id: BreakpointId::from(29),
                },
                FaultLabel::Debug,
                &[27, 0, 28, 29][..],
            ),
            (
                Fault::Debug {
                    pc: 27,
                    kind: BreakpointType::SoftwareBreakRequest,
                    address: 27,
                    id: BreakpointId::NONE,
                },
                FaultLabel::Debug,
                &[27, 3, 27, 0][..],
            ),
            (
                Fault::Vm { pc: 30, address: 31, esr: 32, instruction: true },
                FaultLabel::Vm,
                &[30, 31, 32, 1][..],
            ),
        ] {
            let info = MessageInfo::new(label.value(), expected.len() as u64);
            assert_eq!(decode_fault(info, expected.len(), |index| expected[index]), Ok(fault));
        }
    }

    #[test]
    fn faults_with_missing_or_invalid_words_return_errors() {
        let info = MessageInfo::new(FaultLabel::UnknownSyscall.value(), 4);
        assert_eq!(
            decode_fault(info, 4, |_| panic!("truncated payload was read")),
            Err(FaultDecodeError::Truncated { expected: 11, actual: 4 })
        );

        let info = MessageInfo::new(FaultLabel::Capability.value(), 7);
        assert_eq!(
            decode_fault(info, 4, |index| [1, 2, 0, 4][index]),
            Err(FaultDecodeError::Truncated { expected: 7, actual: 4 })
        );
        assert_eq!(
            decode_fault(info, 7, |index| [1, 2, 0, 4, 65, 0, 0][index]),
            Err(FaultDecodeError::InvalidPayload)
        );

        let info = MessageInfo::new(FaultLabel::Vm.value(), 4);
        assert_eq!(
            decode_fault(info, 4, |index| [1, 2, 3, 2][index]),
            Err(FaultDecodeError::InvalidPayload)
        );
        let info = MessageInfo::new(0, 0);
        assert_eq!(
            decode_fault(info, 0, |_| panic!("unknown payload was read")),
            Err(FaultDecodeError::UnknownLabel(0))
        );
    }

    #[test]
    fn decode_reads_only_the_delivered_registers_and_buffer_words() {
        let info = MessageInfo::new(FaultLabel::UnknownSyscall.value(), 11);
        assert_eq!(
            decode_fault(info, 4, |_| panic!("truncated payload was read")),
            Err(FaultDecodeError::Truncated { expected: 11, actual: 4 })
        );
        let registers = [17, 18, 19, 20];
        let tail = [21, 22, 23, 24, 25, 26, 27];
        assert_eq!(
            decode_fault(info, 11, |index| if index < 4 {
                registers[index]
            } else {
                tail[index - 4]
            }),
            Ok(Fault::UnknownSyscall {
                args: [17, 18, 19, 20, 21, 22, 23, 24],
                number: 25,
                pc: 26,
                sp: 27
            })
        );
    }
}
