// SPDX-License-Identifier: Apache-2.0
//! 中断处理能力与核间中断发送能力的领取。

use moa_sizes::Sizes;
use moa_types::{newtype, repr_enum};

use super::ObjectType;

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
    /// 未知 label 返回 `IllegalOperation`，消息字或附带能力不足返回 `TruncatedMessage`，
    /// 深度越界返回 `RangeError`，槽位寻址失败返回 `FailedLookup`，非空槽返回 `DeleteFirst`。
    pub enum IrqControlOp: u64, start = 1, step = 1 {
        /// 领取一个中断的处理能力，保留现有触发方式。
        ///
        /// ```text
        /// pub fn irq_control_get(ctl: Cap<IrqControl>, untyped: Cap<Untyped>, irq: u64,
        ///     dest_root: Cap<CNode>, dest_index: u64, dest_depth: u64) -> ErrorCode;
        /// ```
        ///
        /// 请求为 `MessageInfo::with_caps(1, 2, 3)`，MR0–MR2 为 `irq`、
        /// `dest_index`、`dest_depth`。附带能力 0、1 为 `untyped`、`dest_root`。
        /// Untyped 必须是 [`HANDLER_SIZE`](Self::HANDLER_SIZE) 字节的普通内存，
        /// 起点按 8 字节对齐。类型、大小或对齐不符返回 `InvalidCapability`。
        /// Untyped 存在派生后代时返回 `RevokeFirst`。
        /// 中断号超出平台范围返回 `RangeError`。已领取、被内核占用或未路由到本核时，
        /// 返回 `RevokeFirst`。
        /// 成功时占用整块 Untyped，并从它派生 [`IrqHandler`](crate::IrqHandler)。
        /// 删除 handler 的最后一份能力后，可以重新领取此中断。
        Get,
        /// 从普通 Untyped 创建绑定编号和目标核集合的核间中断发送能力。
        ///
        /// ```text
        /// pub fn irq_control_issue_ipi_signal(ctl: Cap<IrqControl>, untyped: Cap<Untyped>,
        ///     number: IpiNumber, cpumask: &[u64], dest_root: Cap<CNode>, dest_index: u64,
        ///     dest_depth: u64) -> ErrorCode;
        /// ```
        ///
        /// 请求为 `MessageInfo::with_caps(2, 2, 3 + cpumask.len() as u64)`。
        /// MR0–MR2 为 `number`、`dest_index`、`dest_depth`，MR3 起为 `cpumask`。
        /// 附带能力 0、1 为 `untyped`、`dest_root`。
        /// 请求字数上限为 [`MessageInfo::MAX_MRS`](crate::MessageInfo::MAX_MRS)。
        ///
        /// 掩码使用逻辑 `cpuid`。核 `n` 对应第 `n / 64` 个字的第 `n % 64` 位。
        /// 字数为启动核数除以 64 向上取整。内核按启动 CPU 映射表解析选中的目标。
        /// 缺少掩码字时返回 `TruncatedMessage`。
        /// 掩码过长、未选择任何核或置位超出启动核数时返回 `InvalidArgument`，参数序号为 3。
        /// 中断号越界返回 `RangeError`，平台不支持 IPI 发送时返回 `IllegalOperation`。
        ///
        /// 普通 Untyped 的大小由 [`ipi_signal_size`](Self::ipi_signal_size) 计算，
        /// 起点按 8 字节对齐。
        /// 类型、大小或对齐不符、使用设备内存时返回 `InvalidCapability`。
        /// Untyped 仍有派生后代时返回 `RevokeFirst`。
        /// 成功时占用整块 Untyped，将内核校验过的目标掩码保存在其中。
        /// 新 [`IpiSignal`](crate::IpiSignal) 能力从该 Untyped 派生，直接写入目标空槽。
        /// 调用失败时不占用内存或写入目标槽。
        ///
        /// 同一编号可重复在不同空槽创建能力，各能力的目标集合可以相同或不同。
        /// 创建只授予发送权限，接收端的 handler 由 [`Get`](Self::Get) 单独领取。
        IssueIpiSignal,
    }
}

impl IrqControlOp {
    /// `Get` 所需的普通 Untyped 字节数。
    pub const HANDLER_SIZE: u64 = 40;

    /// 按启动核数计算 `IssueIpiSignal` 所需的普通 Untyped 字节数。
    #[inline]
    pub const fn ipi_signal_size(cpu_count: u64) -> u64 {
        let bytes = cpu_count.div_ceil(64) * u64::SZ_8;
        let min = 1 << ObjectType::MIN_SIZE_BITS;
        if bytes < min { min } else { bytes }
    }
}
