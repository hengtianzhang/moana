// SPDX-License-Identifier: Apache-2.0
//! 内核故障消息及回复约定。

use moa_types::repr_enum;

repr_enum! {
    /// 故障端点收到的消息标签。
    ///
    /// 普通故障通过 TCB 的故障端点发送，Timeout 通过超时端点发送。
    /// 接收方须提供 Reply 保存故障线程；没有可用回复关系时故障线程停止。
    /// 回复 label 为零表示恢复，非零表示停止；故障回复不传递能力。
    pub enum FaultLabel: u64 {
        /// 能力故障：MR0 为故障 PC，MR1 为能力地址，MR2 为接收标记，
        /// MR3 起为 LookupFailure 种类及其详情，不包含 FailedLookup 的源标记。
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
