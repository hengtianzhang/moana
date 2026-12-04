// SPDX-License-Identifier: Apache-2.0
//! 内核故障消息及回复约定。

use core::array;

use moa_time::TimeNs;
use moa_types::repr_enum;

use crate::{BreakpointType, LookupError, MessageInfo};

repr_enum! {
    /// 故障端点收到的消息标签。
    ///
    /// 普通故障通过 TCB 的故障端点发送，Timeout 通过超时端点发送。
    /// 接收方须提供 Reply 保存故障线程；没有可用回复关系时故障线程停止。
    /// 回复 label 为零表示恢复，非零表示停止；故障回复不传递能力。
    pub enum FaultLabel: u64 {
        /// 能力故障：MR0 为故障 PC，MR1 为能力地址，MR2 为接收标记，
        /// MR3 起按 [`LookupError`] 编码，不包含 FailedLookup 的源标记。
        Capability = 1,
        /// 未知 syscall：MR0–MR8 为 x0–x8，MR9、MR10 为故障 PC 和 SP。
        /// 零 label 回复按相同顺序更新有效 MR 前缀，未传回的寄存器保留。
        /// 故障 PC 指向 SVC；模拟调用后须把返回 PC 加四，否则重试原调用。
        UnknownSyscall = 2,
        /// 用户异常：MR0 为 PC，MR1 为 SP，MR2 为 SPSR，MR3 为 ESR。
        /// 零 label 回复用 MR0–MR2 更新 PC、SP、SPSR 的有效前缀。
        UserException = 3,
        /// 预算超时：MR0 为 SC 配置的 badge，MR1 为已消耗的纳秒数。
        /// 零 label 回复可按 UserContext 顺序更新寄存器前缀，不自动补充预算。
        Timeout = 4,
        /// 调试故障：MR0 为 PC，MR1 为 BreakpointType，MR2 为触发地址，
        /// MR3 为硬件槽编号；零 label 回复恢复执行，MR0 可更新 PC。
        Debug = 5,
        /// 地址空间故障：MR0 为 PC，MR1 为 FAR，MR2 为 ESR，MR3 为指令访问标记。
        /// 零 label 回复在原 PC 重试，MR0 可指定新的 PC。
        Vm = 6,
    }
}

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

/// 已解码的故障详情，字段按值保存。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// 能力查找故障。
    Capability {
        /// 故障指令地址。
        pc: u64,
        /// 查找失败的能力地址。
        address: u64,
        /// 是否发生在接收操作。
        receive: bool,
        /// 能力查找失败的具体原因。
        reason: LookupError,
    },
    /// 未知系统调用。
    UnknownSyscall {
        /// 故障时的 x0–x7。
        args: [u64; 8],
        /// x8 中的系统调用号。
        number: u64,
        /// SVC 指令地址。
        pc: u64,
        /// 用户栈指针。
        sp: u64,
    },
    /// 用户态异常。
    UserException {
        /// 故障指令地址。
        pc: u64,
        /// 用户栈指针。
        sp: u64,
        /// 保存的程序状态。
        spsr: u64,
        /// 异常综合寄存器值。
        esr: u64,
    },
    /// 调度预算超时。
    Timeout {
        /// 调度上下文配置的 badge。
        badge: u64,
        /// 已消耗的纳秒数。
        consumed_ns: TimeNs,
    },
    /// 调试故障。
    Debug {
        /// 故障指令地址。
        pc: u64,
        /// 断点、观察点或单步类型。
        kind: BreakpointType,
        /// 触发调试故障的地址。
        address: u64,
        /// 硬件槽编号。
        slot: u64,
    },
    /// 地址空间故障。
    Vm {
        /// 故障指令地址。
        pc: u64,
        /// FAR 中的故障地址。
        address: u64,
        /// 异常综合寄存器值。
        esr: u64,
        /// 是否因取指触发。
        instruction: bool,
    },
}

impl Fault {
    /// 故障消息包含的最大消息字数，含寄存器中的四个字。
    pub const MAX_MRS: usize = 11;

    /// 从查找原因直接写出能力故障的消息字，返回实际发送的消息头。
    pub fn encode_capability(
        pc: u64,
        address: u64,
        receive: bool,
        reason: &LookupError,
        limit: usize,
        mut write: impl FnMut(usize, u64),
    ) -> MessageInfo {
        let mut count = 0;
        let mut emit = |word| {
            if count < limit {
                write(count, word);
                count += 1;
            }
        };
        emit(pc);
        emit(address);
        emit(u64::from(receive));
        reason.encode(emit);
        MessageInfo::new(FaultLabel::Capability.value(), 0, 0, count as u64)
    }

    /// 从寄存器现场或已保存的故障详情直接发送未知系统调用的消息字。
    pub fn encode_unknown_syscall(
        args: &[u64; 8],
        number: u64,
        pc: u64,
        sp: u64,
        limit: usize,
        write: impl FnMut(usize, u64),
    ) -> MessageInfo {
        encode_words(
            FaultLabel::UnknownSyscall,
            args.iter().copied().chain([number, pc, sp]),
            limit,
            write,
        )
    }

    /// 写出至多 `limit` 个消息字，并返回记录实际字数的消息头。
    pub fn encode(&self, limit: usize, write: impl FnMut(usize, u64)) -> MessageInfo {
        match *self {
            Self::Capability { pc, address, receive, ref reason } => {
                Self::encode_capability(pc, address, receive, reason, limit, write)
            },
            Self::UnknownSyscall { ref args, number, pc, sp } => {
                Self::encode_unknown_syscall(args, number, pc, sp, limit, write)
            },
            Self::UserException { pc, sp, spsr, esr } => {
                encode_words(FaultLabel::UserException, [pc, sp, spsr, esr], limit, write)
            },
            Self::Timeout { badge, consumed_ns } => {
                encode_words(FaultLabel::Timeout, [badge, consumed_ns.value()], limit, write)
            },
            Self::Debug { pc, kind, address, slot } => {
                encode_words(FaultLabel::Debug, [pc, kind.value(), address, slot], limit, write)
            },
            Self::Vm { pc, address, esr, instruction } => encode_words(
                FaultLabel::Vm,
                [pc, address, esr, u64::from(instruction)],
                limit,
                write,
            ),
        }
    }

    /// 从消息头和按 MR 顺序排列的消息字解码故障详情。
    ///
    /// # Errors
    ///
    /// 标签未知、消息被截断、字段编码或消息长度无效时返回错误。
    pub fn decode(info: MessageInfo, words: &[u64]) -> Result<Self, FaultDecodeError> {
        Self::decode_from(info, words.len(), |index| words[index])
    }

    /// 从分散的消息字读取故障，例如寄存器前缀和 IPC buffer 中的尾部。
    /// 仅在消息头和长度校验后读取对应变体所需的字，下标小于 `available`。
    ///
    /// # Errors
    ///
    /// 标签、长度和字段的错误与 [`Self::decode`] 相同。
    pub fn decode_from(
        info: MessageInfo,
        available: usize,
        read: impl Fn(usize) -> u64,
    ) -> Result<Self, FaultDecodeError> {
        let label = FaultLabel::try_from(info.label())
            .ok_or(FaultDecodeError::UnknownLabel(info.label()))?;
        let count = usize::try_from(info.nr_mrs()).map_err(|_| FaultDecodeError::InvalidPayload)?;
        if count > Self::MAX_MRS || info.extra_caps() != 0 || info.caps_unwrapped() != 0 {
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
                let length =
                    LookupError::message_words(kind).ok_or(FaultDecodeError::InvalidPayload)?;
                require(3 + length)?;
                let reason = LookupError::decode(
                    length,
                    kind,
                    if length >= 2 { read(4) } else { 0 },
                    if length >= 3 { read(5) } else { 0 },
                    || read(6),
                )
                .ok_or(FaultDecodeError::InvalidPayload)?;
                Ok(Self::Capability {
                    pc: read(0),
                    address: read(1),
                    receive: decode_flag(read(2))?,
                    reason,
                })
            },
            FaultLabel::UnknownSyscall => {
                require(11)?;
                Ok(Self::UnknownSyscall {
                    args: array::from_fn(&read),
                    number: read(8),
                    pc: read(9),
                    sp: read(10),
                })
            },
            FaultLabel::UserException => {
                require(4)?;
                Ok(Self::UserException { pc: read(0), sp: read(1), spsr: read(2), esr: read(3) })
            },
            FaultLabel::Timeout => {
                require(2)?;
                Ok(Self::Timeout { badge: read(0), consumed_ns: TimeNs::from(read(1)) })
            },
            FaultLabel::Debug => {
                require(4)?;
                let kind =
                    BreakpointType::try_from(read(1)).ok_or(FaultDecodeError::InvalidPayload)?;
                Ok(Self::Debug { pc: read(0), kind, address: read(2), slot: read(3) })
            },
            FaultLabel::Vm => {
                require(4)?;
                Ok(Self::Vm {
                    pc: read(0),
                    address: read(1),
                    esr: read(2),
                    instruction: decode_flag(read(3))?,
                })
            },
        }
    }
}

fn encode_words(
    label: FaultLabel,
    words: impl IntoIterator<Item = u64>,
    limit: usize,
    mut write: impl FnMut(usize, u64),
) -> MessageInfo {
    let mut count = 0;
    for word in words.into_iter().take(limit) {
        write(count, word);
        count += 1;
    }
    MessageInfo::new(label.value(), 0, 0, count as u64)
}

const fn decode_flag(word: u64) -> Result<bool, FaultDecodeError> {
    match word {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(FaultDecodeError::InvalidPayload),
    }
}
