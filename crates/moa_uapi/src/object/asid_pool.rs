// SPDX-License-Identifier: Apache-2.0
//! 地址空间标识符的分配。

use moa_types::repr_enum;

repr_enum! {
    /// [`AsidPool`](crate::AsidPool) 能力接受的方法编号。
    ///
    /// 通过 [`Syscall::Call`](crate::Syscall::Call) 调用，目标能力位于 `x0`。
    /// 原型描述语义参数。回复 label 为 [`ErrorCode`](crate::ErrorCode)，
    /// 成功时 `x0` 为零，回复不含 MR 或能力。
    /// 未知 label 返回 `IllegalOperation`，缺少附带能力返回 `TruncatedMessage`。
    pub enum AsidPoolOp: u64 {
        /// 给尚未登记的 `VSpace` 分配一个非零 ASID。
        ///
        /// `pub fn asid_pool_assign(pool: Cap<AsidPool>, vspace: Cap<VSpace>) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::with_caps(1, 1, 0)`，附带能力 0 为 `vspace`。
        /// 成功时修改该 `VSpace` 能力的 ASID 元数据并登记根页表；不返回 ASID 数字。
        /// 此后才可复制根页表能力、安装到 TCB、挂接子页表和映射 Frame。
        ///
        /// `VSpace` 类型错误或已分配 ASID、池能力与登记不符时返回 `InvalidCapability`；
        /// 池已经失效返回 `FailedLookup`，池中没有可用 ASID 返回 `DeleteFirst`。
        /// 池与根页表的最终删除负责撤销相关 ASID 登记。
        /// 内核用两级位图定位编号最小的空闲 ASID，分配所需的位图操作次数有固定上界。
        Assign = 1,
    }
}
