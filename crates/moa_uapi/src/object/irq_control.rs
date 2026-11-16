// SPDX-License-Identifier: Apache-2.0
//! 中断处理能力与 SGI 发送能力的领取。

use moa_types::repr_enum;

repr_enum! {
    /// 中断触发方式。
    pub enum IrqTrigger: u64 {
        /// 电平触发。
        Level = 0,
        /// 边沿触发。
        Edge = 1,
    }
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
        /// 领取中断处理能力，并配置电平或边沿触发。
        ///
        /// `pub fn irq_control_get_trigger(ctl: Cap<IrqControl>, irq: u64,
        /// trigger: IrqTrigger, dest_root: Cap<CNode>, dest_index: u64,
        /// dest_depth: u64) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(2, 0, 1, 4)`。
        /// MR0–MR3 为 `irq`、`trigger`、`dest_index`、`dest_depth`；附带能力 0 为 `dest_root`。
        /// 中断归属和槽位规则同 [`Get`](Self::Get)，触发方式在全部参数检查通过后设置。
        /// 触发值只接受 0、1，否则返回 `InvalidArgument`；
        /// 平台不支持配置此中断的触发方式时返回 `IllegalOperation`。
        GetTrigger,
        /// 创建固定目标与 SGI 编号的发送能力。
        ///
        /// `pub fn irq_control_issue_sgi_signal(ctl: Cap<IrqControl>, sgi: u64,
        /// target: u64, dest_root: Cap<CNode>, dest_index: u64, dest_depth: u64) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(3, 0, 1, 4)`。
        /// MR0–MR3 为 `sgi`、`target`、`dest_index`、`dest_depth`；附带能力 0 为 `dest_root`。
        /// `sgi` 为 0–15，越界返回 `RangeError`；新能力类型为 [`SgiSignal`](crate::SgiSignal)。
        /// GICv2 的 `target` 是 0–7 的 CPU interface 编号；
        /// GICv3 使用紧凑的 32 位 Aff3:Aff2:Aff1:Aff0，每级占八位。
        /// 它不是内核逻辑 CPU 下标，也不是未经整理的 MPIDR 值。
        /// 目标编码无效返回 `InvalidArgument`，平台无 SGI 支持返回 `IllegalOperation`。
        /// 编码合法不保证物理核存在或已经启动。创建能力不发送中断，也不领取接收 handler。
        IssueSgiSignal,
    }
}
