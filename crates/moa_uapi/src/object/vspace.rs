// SPDX-License-Identifier: Apache-2.0
//! 地址空间的缓存维护。

use moa_types::repr_enum;

repr_enum! {
    /// [`VSpace`](crate::VSpace) 能力接受的方法编号。
    ///
    /// 通过 [`Syscall::Call`](crate::Syscall::Call) 调用，目标能力位于 `x0`。
    /// 原型描述语义参数。回复 label 为 [`ErrorCode`](crate::ErrorCode)，
    /// 成功时 `x0` 为零，回复不含 MR 或能力。
    /// 所有方法的 MR0、MR1 都是虚拟地址 `start`、`end`，表示非空半开区间。
    /// `VSpace` 必须已分配 ASID；区间不能越过 `start` 所在的一个叶映射边界。
    /// 若 `start` 没有叶映射则直接成功，不继续查找范围内后面的页。
    ///
    /// 未知 label 或访问内核区域返回 `IllegalOperation`，参数不足返回 `TruncatedMessage`；
    /// 空区间或反向区间返回 `InvalidArgument`，跨叶映射返回 `RangeError`；
    /// `VSpace` 能力无效返回 `InvalidCapability`，ASID 查找失败返回 `FailedLookup`。
    /// 大范围请求可分批维护并在批间抢占。成功返回时整个区间已维护。
    /// 调用方须协调该范围内的其他访问和映射改动。续跑时映射失效或与原映射不符，
    /// 调用会返回映射错误，已完成批次的效果保留。
    /// 范围边界可能影响同一缓存行内的相邻字节。
    /// 页映射由 [`FrameOp::Map`](crate::FrameOp::Map) 操作，不属于 `VSpace` 方法。
    pub enum VSpaceOp: u64, start = 1, step = 1 {
        /// 将脏数据缓存写回到一致性点。
        ///
        /// `pub fn vspace_clean_data(vspace: Cap<VSpace>, start: u64, end: u64) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(1, 2)`，MR0、MR1 为 `start`、`end`。
        CleanData,
        /// 使数据缓存失效。
        ///
        /// `pub fn vspace_invalidate_data(vspace: Cap<VSpace>, start: u64, end: u64) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(2, 2)`，MR0、MR1 为 `start`、`end`。
        /// `AArch64` EL1 要求该叶映射可写，否则返回 `IllegalOperation`。
        /// 区间内部的脏数据可能丢失，调用者须与其他 CPU 或设备协调访问。
        InvalidateData,
        /// 写回脏数据并使数据缓存失效。
        ///
        /// ```text
        /// pub fn vspace_clean_invalidate_data(vspace: Cap<VSpace>, start: u64,
        ///     end: u64) -> ErrorCode;
        /// ```
        ///
        /// 请求为 `MessageInfo::new(3, 2)`，MR0、MR1 为 `start`、`end`。
        CleanInvalidateData,
        /// 将数据写到统一点并使对应指令缓存失效。
        ///
        /// ```text
        /// pub fn vspace_unify_instruction(vspace: Cap<VSpace>, start: u64, end: u64) -> ErrorCode;
        /// ```
        ///
        /// 请求为 `MessageInfo::new(4, 2)`，MR0、MR1 为 `start`、`end`。
        /// 本核通过指定的用户 VA 同步取指。存在多个执行别名时，应分别同步。
        /// 跨核发布和执行共享代码由应用协调。
        UnifyInstruction,
    }
}
