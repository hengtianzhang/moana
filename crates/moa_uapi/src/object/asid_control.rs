// SPDX-License-Identifier: Apache-2.0
//! ASID 池的配置。

use moa_sizes::Sizes;
use moa_types::repr_enum;

repr_enum! {
    /// [`AsidControl`](crate::AsidControl) 能力接受的方法编号。
    ///
    /// 通过 [`Syscall::Call`](crate::Syscall::Call) 调用，目标能力位于 `x0`。
    /// 原型描述语义参数，不提供调用函数。回复 label 为 [`ErrorCode`](crate::ErrorCode)，
    /// 成功时 `x0` 为零，回复不含 MR 或能力。目标和附带能力查找遵循 syscall 故障规则。
    /// 未知 label 返回 `IllegalOperation`，消息字或附带能力不足返回 `TruncatedMessage`。
    pub enum AsidControlOp: u64 {
        /// 给未配置的 ASID 池分配 ASID 范围，并原地启用该能力。
        ///
        /// ```text
        /// pub fn asid_control_configure_pool(ctl: Cap<AsidControl>,
        ///     pool: Cap<AsidPool>) -> ErrorCode;
        /// ```
        ///
        /// 请求为 `MessageInfo::with_caps(1, 1, 0)`。
        /// 附带能力 0 为通过 [`Retype`](crate::UntypedOp::Retype) 创建的 `pool`。
        /// 对象类型错误返回 `InvalidCapability`，参数序号为 0。
        /// 池已配置返回 `IllegalOperation`，全局池表已满返回 `DeleteFirst`。
        /// 查找空闲范围的耗时随全局池表占用情况变化。
        ConfigurePool = 1,
    }
}

impl AsidControlOp {
    /// `Retype` 分配一个 ASID 池占用的字节数。
    pub const POOL_SIZE: u64 = u64::SZ_4K;
}
