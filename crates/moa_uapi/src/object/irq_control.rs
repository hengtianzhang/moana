// SPDX-License-Identifier: Apache-2.0
//! 中断处理与核间中断发送对象的配置。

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
    /// 成功时原地启用附带能力，回复不含 MR 或能力。
    /// 未知 label 或对象已配置返回 `IllegalOperation`。
    /// 消息字或附带能力不足返回 `TruncatedMessage`。
    /// 附带对象类型错误返回 `InvalidCapability`，参数序号为 0。
    pub enum IrqControlOp: u64, start = 1, step = 1 {
        /// 为未配置的 `IrqHandler` 领取一个中断，保留现有触发方式。
        ///
        /// ```text
        /// pub fn irq_control_configure_handler(ctl: Cap<IrqControl>, handler: Cap<IrqHandler>,
        ///     irq: u64) -> ErrorCode;
        /// ```
        ///
        /// 请求为 `MessageInfo::with_caps(1, 1, 1)`，MR0 为 `irq`，
        /// 附带能力 0 为通过 [`Retype`](crate::UntypedOp::Retype) 创建的 `handler`。
        /// 中断号超出平台范围返回 `RangeError`。已领取、被内核占用或未路由到本核时，
        /// 返回 `RevokeFirst`。
        /// 删除 handler 的最后一份能力后，可以重新领取此中断。
        ConfigureHandler,
        /// 为未配置的 `IpiSignal` 设定编号和目标核集合。
        ///
        /// ```text
        /// pub fn irq_control_configure_ipi_signal(ctl: Cap<IrqControl>, signal: Cap<IpiSignal>,
        ///     number: IpiNumber, cpumask: &[u64]) -> ErrorCode;
        /// ```
        ///
        /// 请求为 `MessageInfo::with_caps(2, 1, 1 + cpumask.len() as u64)`。
        /// MR0 为 `number`，MR1 起为 `cpumask`。
        /// 附带能力 0 为通过 [`Retype`](crate::UntypedOp::Retype) 创建的 `signal`。
        /// 请求字数上限为 [`MessageInfo::MAX_MRS`](crate::MessageInfo::MAX_MRS)。
        ///
        /// 掩码使用逻辑 `cpuid`。核 `n` 对应第 `n / 64` 个字的第 `n % 64` 位。
        /// 字数为启动核数除以 64 向上取整。内核按启动 CPU 映射表解析选中的目标。
        /// 缺少掩码字时返回 `TruncatedMessage`。
        /// 掩码过长、未选择任何核或置位超出启动核数时返回 `InvalidArgument`，参数序号为 1。
        /// 中断号越界返回 `RangeError`，平台不支持 IPI 发送时返回 `IllegalOperation`。
        ///
        /// 成功时将内核校验过的目标掩码保存到 `IpiSignal` 的后备内存。
        /// 同一编号可以配置多个对象，各对象的目标集合可以相同或不同。
        /// 接收端的 handler 通过 [`ConfigureHandler`](Self::ConfigureHandler) 单独启用。
        ConfigureIpiSignal,
    }
}
