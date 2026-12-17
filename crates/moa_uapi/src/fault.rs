// SPDX-License-Identifier: Apache-2.0
//! 内核故障消息及回复约定。

use moa_time::TimeNs;
use moa_types::repr_enum;

use crate::{BreakpointId, BreakpointType, LookupError};

repr_enum! {
    /// 故障端点收到的消息标签。
    ///
    /// 普通故障通过 TCB 的故障端点发送。
    /// 调试故障优先使用调试端点，端点不可用时改用普通故障端点。
    /// 超时故障只通过超时端点发送。该端点不可用时，线程等待预算补充。
    /// 接收方须提供 Reply 保存故障线程；没有可用回复关系时故障线程停止。
    /// 回复 label 为零表示恢复，非零表示停止；故障回复不传递能力。
    pub enum FaultLabel: u64 {
        /// 能力故障：MR0 为故障 PC，MR1 为能力地址，MR2 为接收标记，
        /// MR3 起按 [`LookupError`] 编码，不包含 `FailedLookup` 的源标记。
        Capability = 1,
        /// 未知 syscall：MR0–MR8 为 x0–x8，MR9、MR10 为故障 PC 和 SP。
        /// 零 label 回复按相同顺序更新有效 MR 前缀，未传回的寄存器保留。
        /// 故障 PC 指向 SVC；模拟调用后须把返回 PC 加四，否则重试原调用。
        UnknownSyscall = 2,
        /// 用户异常：MR0 为 PC，MR1 为 SP，MR2 为 SPSR，MR3 为 ESR。
        /// 零 label 回复用 MR0–MR2 更新 PC、SP、SPSR 的有效前缀。
        UserException = 3,
        /// 预算超时：MR0 为 SC 配置的 badge，MR1 为已消耗的纳秒数。
        /// 零 label 回复依次按 PC、SP、SPSR、x0–x30、`TPIDR_EL0`、`TPIDRRO_EL0` 更新前缀，
        /// 不自动补充预算。
        Timeout = 4,
        /// 调试故障：MR0 为 PC，MR1 为 BreakpointType，MR2 为触发地址，
        /// MR3 为断点 ID，零表示无对应配置。零 label 回复可用 MR0 更新 PC。
        /// 用户态 `BRK` 上报 [`BreakpointType::Instruction`]，触发地址为 PC，
        /// ID 为 [`BreakpointId::NONE`]。调试器自行保存、改写和恢复指令，
        /// 每次改写后通过目标执行映射同步取指。
        Debug = 5,
        /// 地址空间故障：MR0 为 PC，MR1 为 FAR，MR2 为 ESR，MR3 为指令访问标记。
        /// 零 label 回复在原 PC 重试，MR0 可指定新的 PC。
        Vm = 6,
    }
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
        /// 本次命中对应的断点 ID。无对应配置时为 [`BreakpointId::NONE`]。
        id: BreakpointId,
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
