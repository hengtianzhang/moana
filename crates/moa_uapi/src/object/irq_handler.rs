// SPDX-License-Identifier: Apache-2.0
//! 中断通知的绑定与确认。

use moa_types::repr_enum;

repr_enum! {
    /// [`IrqHandler`](crate::IrqHandler) 能力接受的方法编号。
    ///
    /// 通过 [`Syscall::Call`](crate::Syscall::Call) 调用，目标能力位于 `x0`。
    /// 原型描述语义参数。回复 label 为 [`ErrorCode`](crate::ErrorCode)，
    /// 成功时 `x0` 为零，回复不含 MR 或能力。
    /// 同一中断的能力副本共享通知绑定和确认状态。
    /// 未知 label 返回 `IllegalOperation`，缺少附带能力返回 `TruncatedMessage`。
    pub enum IrqHandlerOp: u64, start = 1, step = 1 {
        /// 设置中断到达时发送信号的 Notification。
        ///
        /// ```text
        /// pub fn irq_handler_set_notification(handler: Cap<IrqHandler>,
        ///     ntfn: Cap<Notification>) -> ErrorCode;
        /// ```
        ///
        /// 请求为 `MessageInfo::with_caps(1, 1, 0)`，附带能力 0 为 `ntfn`。
        /// 必须是具有 Write 权限的 Notification，否则返回 `InvalidCapability`。
        /// 内核保留该能力及 badge，替换原绑定；中断到达时按此 badge 发出通知。
        /// 多次中断的信号可能合并，不代表精确的中断次数。此调用不隐含 Ack。
        SetNotification,
        /// 确认中断。
        ///
        /// `pub fn irq_handler_ack(handler: Cap<IrqHandler>) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(2, 0)`。
        /// 首次确认解除普通中断的屏蔽，处理后确认完成去激活。
        /// 驱动须先清除设备侧中断源，持续有效的电平可能立即重触发。
        /// LPI 的 Ack 直接成功。
        Ack,
        /// 解除通知对象绑定。
        ///
        /// `pub fn irq_handler_clear(handler: Cap<IrqHandler>) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(3, 0)`。
        /// 没有绑定时也成功；不隐含 Ack，不清除 Notification 中已累积的 badge。
        /// 解除 LPI 绑定前须屏蔽设备侧向量。
        Clear,
    }
}
