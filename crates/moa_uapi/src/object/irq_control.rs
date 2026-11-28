// SPDX-License-Identifier: Apache-2.0
//! 中断处理能力与核间中断发送能力的领取。

use moa_types::{newtype, repr_enum};

newtype! {
    /// 核间中断编号，对应 GIC 的 SGI 号，范围为 `0..=15`。
    pub struct IpiNumber(u64), range = 0..=15;
}

repr_enum! {
    /// [`IrqControl`](crate::IrqControl) 能力接受的方法编号。
    ///
    /// 通过 [`Syscall::Call`](crate::Syscall::Call) 调用，目标能力位于 `x0`。
    /// 原型描述语义参数。回复 label 为 [`ErrorCode`](crate::ErrorCode)，
    /// 成功时 `x0` 为零，回复不含 MR 或能力，新能力直接写入指定空槽。
    /// 目标槽按 [`CNodeOp`](crate::CNodeOp) 的规则寻址，深度使用完整消息字，范围为 1–64。
    /// 未知 label 返回 `IllegalOperation`，参数不足返回 `TruncatedMessage`，
    /// 深度越界返回 `RangeError`，槽位寻址失败返回 `FailedLookup`，非空槽返回 `DeleteFirst`。
    pub enum IrqControlOp: u64, start = 1, step = 1 {
        /// 领取一个中断的处理能力，保留现有触发方式。
        ///
        /// `pub fn irq_control_get(ctl: Cap<IrqControl>, irq: u64,
        /// dest_root: Cap<CNode>, dest_index: u64, dest_depth: u64) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(1, 0, 1, 3)`。
        /// MR0–MR2 为 `irq`、`dest_index`、`dest_depth`，附带能力 0 为 `dest_root`。
        /// 新能力类型为 [`IrqHandler`](crate::IrqHandler)。
        /// 中断号超过平台范围返回 `RangeError`；已领取或被内核占用返回 `RevokeFirst`。
        /// 已有 handler 的所有副本都删除后才能重新领取，不允许两个独立 handler。
        Get,
        /// 创建绑定编号和目标核集合的核间中断发送能力。
        ///
        /// `pub fn irq_control_issue_ipi_signal(ctl: Cap<IrqControl>, number: IpiNumber,
        /// cpumask: &[u64], dest_root: Cap<CNode>, dest_index: u64, dest_depth: u64) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(2, 0, 1, 3 + cpumask.len() as u64)`。
        /// MR0–MR2 为 `number`、`dest_index`、`dest_depth`，MR3 起为 `cpumask`。
        /// 附带能力 0 为 `dest_root`。
        /// 请求字数上限为 [`MessageInfo::MAX_MRS`](crate::MessageInfo::MAX_MRS)。
        ///
        /// 掩码使用逻辑 `cpuid`。核 `n` 对应第 `n / 64` 个字的第 `n % 64` 位。
        /// 字数为启动核数除以 64 向上取整。内核按启动 CPU 映射表解析选中的目标。
        /// 缺少掩码字时返回 `TruncatedMessage`。
        /// 掩码过长、未选择任何核或置位超出启动核数时返回 `InvalidArgument`，参数序号为 3。
        /// 中断号越界返回 `RangeError`，平台不支持 IPI 发送时返回 `IllegalOperation`。
        ///
        /// 新能力类型为 [`IpiSignal`](crate::IpiSignal)。
        /// 同一编号可重复在不同空槽创建能力，各能力的目标集合可以相同或不同。
        /// 创建只授予发送权限，接收端的 handler 由 [`Get`](Self::Get) 单独领取。
        IssueIpiSignal,
    }
}

impl IrqControlOp {
    /// `IssueIpiSignal` 请求中第一个 CPU 掩码字的 MR 下标。
    pub const IPI_MASK_START: u64 = 3;
}
