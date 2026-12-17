// SPDX-License-Identifier: Apache-2.0
//! 物理页映射及缓存维护。

use moa_types::{newtype, repr_enum};

newtype! {
    /// 物理地址，占一个 64 位消息字；数值本身不授予访问权限。
    pub struct PhysAddr(u64);
}

repr_enum! {
    /// [`Frame`](crate::Frame) 能力接受的方法编号。
    ///
    /// 通过 [`Syscall::Call`](crate::Syscall::Call) 调用，目标能力位于 `x0`。
    /// 原型描述语义参数。回复 label 为 [`ErrorCode`](crate::ErrorCode)，`x0` 为零；
    /// 成功回复除明确列出的 MR 外不含数据，也不返回能力。失败时 MR 保存错误详情。
    /// 未知 label 返回 `IllegalOperation`，参数不足返回 `TruncatedMessage`。
    /// 每份 Frame 能力只记录一个映射；派生副本保留物理页和权限，清除映射记录，
    /// 可用来建立其他映射。复制能力不复制物理内存。
    ///
    /// 四个缓存方法都以 MR0、MR1 传递页内字节偏移 `start`、`end`，
    /// 要求 `0 <= start < end <= 页大小`，否则返回 `InvalidArgument`。
    /// 能力必须记录仍然有效的映射；未映射返回 `IllegalOperation`，
    /// ASID 已失效返回 `FailedLookup`，叶映射与能力记录不符返回 `InvalidCapability`。
    /// 设备映射的缓存维护返回 `IllegalOperation`。
    /// 大范围请求可分批维护并在批间抢占。成功返回时整个区间已维护。
    /// 调用方须协调该范围内的其他访问和映射改动。续跑时映射失效或与原映射不符，
    /// 调用会返回映射错误，已完成批次的效果保留。
    /// 范围边界可能影响同一缓存行内的相邻字节。
    pub enum FrameOp: u64, start = 1, step = 1 {
        /// 建立或更新一个物理页映射。
        ///
        /// ```text
        /// pub fn page_map(frame: Cap<Frame>, vspace: Cap<VSpace>, vaddr: u64, rights: CapRights,
        ///     attr: VmAttributes) -> ErrorCode;
        /// ```
        ///
        /// 请求为 `MessageInfo::with_caps(1, 1, 3)`。
        /// MR0–MR2 为 `vaddr`、`rights`、`attr`，附带能力 0 为 `vspace`。
        /// 地址须按 Frame 大小对齐，整个页处于用户地址区域，且路径已有所需页表。
        /// 权限受 Frame 能力自身读写权限限制，Grant 和 `GrantReply` 不参与页权限计算。
        /// `AArch64` 不支持仅写的用户页；没有 Read 权限时不会得到用户可写映射。
        /// 内存类型和执行权限由 [`VmAttributes`](crate::VmAttributes) 决定。
        /// 设备 Frame 固定使用 Device 属性。普通 Frame 默认使用普通可缓存内存。
        /// `NOCACHE` 选择普通不可缓存内存，
        /// `DEVICE` 选择设备内存。两位同时设置返回 `InvalidArgument`。
        /// `UXN` 禁止用户态执行普通内存页，`DEVICE` 映射始终禁止执行。
        ///
        /// 已记录映射的能力只能更新同一 ASID、同一地址；建立其他映射需先 Unmap 或复制能力。
        /// 目标相同大小的叶槽即使已有映射也会被替换，不返回 `DeleteFirst`；
        /// 被替换映射的其他 Frame 能力可能留下失效记录。
        ///
        /// 对齐错误返回 `AlignmentError`，地址越界或与原记录不同返回 `InvalidArgument`；
        /// `VSpace` 无效或与原 ASID 不同返回 `InvalidCapability`，
        /// ASID 查找失败或页表未到达正确层级返回 `FailedLookup`。
        /// 映射更新包含必要的页表与 TLB 维护，不能据消息长度推断固定耗时。
        Map,
        /// 解除本能力记录的映射。
        ///
        /// `pub fn page_unmap(frame: Cap<Frame>) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(2, 0)`。
        /// 未映射也成功；若页表项仍对应本物理页，则移除该映射并维护 TLB。
        /// 总是清除本能力的映射记录，不撤销其他副本建立的映射，不释放物理页。
        Unmap,
        /// 读取物理页的起始地址。
        ///
        /// `pub fn page_get_address(frame: Cap<Frame>) -> (ErrorCode, PhysAddr);`
        ///
        /// 请求为 `MessageInfo::new(3, 0)`，成功回复 MR0 为 `paddr`。
        /// 不要求已映射；物理地址不等于设备的 DMA 总线地址，也不完成 DMA 配置。
        GetAddress,
        /// 将指定页内范围的脏数据写回到一致性点。
        ///
        /// `pub fn page_clean_data(frame: Cap<Frame>, start: u64, end: u64) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(4, 2)`，MR0、MR1 为 `start`、`end`。
        CleanData,
        /// 使指定页内范围的数据缓存失效。
        ///
        /// `pub fn page_invalidate_data(frame: Cap<Frame>, start: u64, end: u64) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(5, 2)`，MR0、MR1 为 `start`、`end`。
        /// `AArch64` EL1 要求实际叶映射可写，否则返回 `IllegalOperation`。
        /// 区间内部脏数据可能丢失，调用者须与其他 CPU 或设备协调访问。
        InvalidateData,
        /// 写回并失效指定页内范围的数据缓存。
        ///
        /// ```text
        /// pub fn page_clean_invalidate_data(frame: Cap<Frame>, start: u64, end: u64) -> ErrorCode;
        /// ```
        ///
        /// 请求为 `MessageInfo::new(6, 2)`，MR0、MR1 为 `start`、`end`。
        CleanInvalidateData,
        /// 将数据写到统一点并使对应指令缓存失效。
        ///
        /// `pub fn page_unify_instruction(frame: Cap<Frame>, start: u64, end: u64) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(7, 2)`，MR0、MR1 为 `start`、`end`。
        /// 本核通过此能力记录的用户 VA 同步取指。存在多个执行别名时，应分别同步。
        /// 跨核发布和执行共享代码由应用协调。
        UnifyInstruction,
    }
}
