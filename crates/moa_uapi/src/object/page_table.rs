// SPDX-License-Identifier: Apache-2.0
//! 非根级页表的挂接与摘除。

use moa_types::repr_enum;

repr_enum! {
    /// [`PageTable`](crate::PageTable) 能力接受的方法编号。
    ///
    /// 通过 [`Syscall::Call`](crate::Syscall::Call) 调用，目标能力位于 `x0`。
    /// 原型描述语义参数。回复 label 为 [`ErrorCode`](crate::ErrorCode)，
    /// 成功时 `x0` 为零，回复不含 MR 或能力。
    /// 未知 label 返回 `IllegalOperation`，参数不足返回 `TruncatedMessage`。
    /// 页表遍历、清零和 TLB 维护会影响执行时间。
    pub enum PageTableOp: u64, start = 1, step = 1 {
        /// 把页表挂到指定虚拟地址路径上的首个缺失层级。
        ///
        /// ```text
        /// pub fn page_table_map(pt: Cap<PageTable>, vspace: Cap<VSpace>, vaddr: u64,
        ///     attr: VmAttributes) -> ErrorCode;
        /// ```
        ///
        /// 请求为 `MessageInfo::new(1, 0, 1, 2)`。
        /// MR0、MR1 为 `vaddr`、`attr`，附带能力 0 为 `vspace`。
        /// `attr` 在 AArch64 上忽略，调用者填 `VmAttributes::empty()`。
        /// VSpace 必须已分配 ASID，目标页表能力必须尚未映射。
        /// 挂接层级由遍历结果决定，`vaddr` 的层内偏移被忽略，不要求覆盖范围对齐。
        ///
        /// 目标能力已映射或 VSpace 无效返回 `InvalidCapability`；
        /// 地址超出用户区域返回 `InvalidArgument`，ASID 查找失败返回 `FailedLookup`；
        /// 遇到叶映射或已经到达末级页表返回 `DeleteFirst`。
        Map,
        /// 摘下页表并清空其中的页表项。
        ///
        /// `pub fn page_table_unmap(pt: Cap<PageTable>) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(2, 0, 0, 0)`。
        /// 必须只剩该页表的最后一份能力，否则返回 `RevokeFirst`。
        /// 未挂接时也成功。成功后清除本能力的映射记录，并执行必要的 TLB 维护。
        /// 原子树下的 Frame 和 PageTable 能力不会递归删除，映射记录可能已经失效；
        /// 重用这些能力前须逐个 Unmap，以清除旧记录。
        /// 已挂接的页表能力可派生复制，未挂接的页表能力不能复制。
        Unmap,
    }
}
