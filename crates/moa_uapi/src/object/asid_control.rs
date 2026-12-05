// SPDX-License-Identifier: Apache-2.0
//! ASID 池的创建。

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
        /// 从普通 Untyped 创建 ASID 池，把能力写入目标空槽。
        ///
        /// ```text
        /// pub fn asid_control_make_pool(ctl: Cap<AsidControl>, untyped: Cap<Untyped>,
        ///     dest_root: Cap<CNode>, dest_index: u64, dest_depth: u64) -> ErrorCode;
        /// ```
        ///
        /// 请求为 `MessageInfo::with_caps(1, 2, 2)`。
        /// MR0、MR1 为 `dest_index`、`dest_depth`；附带能力 0、1 为 `untyped`、`dest_root`。
        /// 深度为 1–64，按 [`CNodeOp`](crate::CNodeOp) 的规则精确寻址目标槽。
        /// Untyped 必须恰为 [`POOL_SIZE`](Self::POOL_SIZE) 字节，起点按 4 KiB 对齐。
        /// 它必须是普通内存，且不存在派生后代。
        /// 成功时消耗整块内存、清零池并登记其 ASID 范围；不通过回复传回新能力。
        ///
        /// 内存类型、大小或对齐错误返回 `InvalidCapability`，仍有后代返回 `RevokeFirst`；
        /// 全局池表已满或目标槽非空返回 `DeleteFirst`，深度越界返回 `RangeError`，
        /// 目标槽寻址失败返回 `FailedLookup`。
        /// 查找空闲池的耗时随全局池表占用情况变化，另有固定大小的内存清零。
        MakePool = 1,
    }
}

impl AsidControlOp {
    /// 一个 ASID 池需要的普通 Untyped 大小。
    pub const POOL_SIZE: u64 = u64::SZ_4K;
}
