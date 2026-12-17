// SPDX-License-Identifier: Apache-2.0
//! Untyped 能力的对象方法。

use moa_sizes::Sizes;
use moa_types::repr_enum;

repr_enum! {
    /// [`Untyped`](crate::Untyped) 能力接受的方法编号。
    ///
    /// 编号写入请求的 [`MessageInfo::label`](crate::MessageInfo::label)，
    /// 用 [`Syscall::Call`](crate::Syscall::Call) 调用目标能力并接收结果。
    /// 此编号只在 Untyped 对象内解释，不占用新的系统调用编号。
    /// 也可使用发送调用执行方法，但无法获得操作结果。
    ///
    /// 原型描述对象方法的语义参数，不表示本 crate 提供调用函数；
    /// 参数在消息字和附带能力中的位置由各方法规定。
    pub enum UntypedOp: u64 {
        /// 从 Untyped 创建对象，并把新能力放入目标 `CNode` 的连续空槽。
        ///
        /// ```text
        /// pub fn untyped_retype(untyped: Cap<Untyped>, ty: ObjectType, object_arg: u64,
        ///     dest_root: Cap<CNode>, dest_index: u64, dest_depth: u64, offset: u64,
        ///     count: u64, alignment: u64) -> (ErrorCode, u64);
        /// ```
        ///
        /// `untyped`（`x0`）为调用目标，请求消息头为 `MessageInfo::with_caps(1, 1, 7)`。
        /// 调用线程须提供可读的 IPC buffer，供内核读取 MR4–MR6 和附带能力 0。
        ///
        /// | 消息项 | 传递位置 | 参数 | 含义 |
        /// | --- | --- | --- | --- |
        /// | MR0 | `x2` | `ty` | [`ObjectType`](crate::ObjectType) 的整数值 |
        /// | MR1 | `x3` | `object_arg` | 对象类型专用参数 |
        /// | MR2 | `x4` | `dest_index` | 从 `dest_root` 查找目标 `CNode` 的索引 |
        /// | MR3 | `x5` | `dest_depth` | 解析 `dest_index` 的位数，范围为 0–64 |
        /// | MR4 | `msg[4]` | `offset` | 目标 `CNode` 中首个接收槽的下标 |
        /// | MR5 | `msg[5]` | `count` | 连续创建的对象和能力数量 |
        /// | MR6 | `msg[6]` | `alignment` | 每个对象的最小对齐字节数，0 使用默认对齐 |
        /// | 附带能力 0 | `caps_or_badges[0]` | `dest_root` | 查找目标 `CNode` 的起点 |
        ///
        /// 回复的 `x0` 为零，`x1` 的 label 按 [`ErrorCode`](crate::ErrorCode) 解释。
        /// 成功回复只有 MR0，返回本批对象末尾相对源 Untyped 物理起点的偏移，
        /// 单位为字节，包含对齐填充。后续分配按源能力的当前游标继续。
        /// 新能力直接写入目标槽，不通过回复传回；失败时，回复 MR 保存错误详情。
        ///
        /// `dest_depth` 为零时，直接使用 `dest_root` 指向的 CNode，忽略 `dest_index`；
        /// 否则从 `dest_root` 解析指定的位数，解析结果必须是一个 `CNode`。
        /// 从 `offset` 开始的连续 `count` 个槽必须全部为空，且不能越过该 `CNode` 的边界。
        /// `count` 的范围为 `1..=UntypedOp::MAX_OBJECTS`。
        ///
        /// `object_arg` 的含义由 `ty` 决定。
        ///
        /// - Untyped 的大小以字节计，至少为 `1 << ObjectType::MIN_SIZE_BITS` 字节，
        ///   且须为 8 的倍数。默认对齐为 8 字节。
        ///   大小超过 [`MAX_EXACT_SIZE`](Self::MAX_EXACT_SIZE) 时须为 2 的幂。
        /// - SchedContext：分配的补充记录总数，包含两个基础项，至少为 2。
        /// - PmuContext：每个上下文的事件容量。最少为 1，
        ///   最多为本核的可编程计数器数加 1，额外一项对应专用周期计数器。
        /// - CNode：槽数的以 2 为底的对数，至少为 1。
        /// - 其他类型：内核按类型确定大小，忽略该参数，调用方应填零。
        ///
        /// 除 Untyped、SchedContext 和 `PmuContext` 外均要求 `object_arg < 64`。
        /// 单个对象至多占用 `1 << ObjectType::MAX_SIZE_BITS` 字节。
        /// 非零的 `alignment` 须为 2 的幂，且至多为单个对象的最大字节数。
        /// 内核以对象默认对齐和 `alignment` 的较大值对齐每个对象的物理起点。
        /// `offset` 只控制能力写入位置，不指定物理内存偏移；对齐跳过的空间也被消耗。
        /// 只要仍有派生对象，就不会复用前面的空洞；全部派生对象删除后，
        /// 下一次重类型化可以重置游标并从头使用该内存块。
        ///
        /// 内核对象在 Retype 时统一清零并初始化必要字段。
        /// 创建子 Untyped 只划分区间。
        /// 创建任何大小的 Frame 都保留原有内容，普通 RAM 的使用方负责初始化。
        /// 设备和共享 Untyped 只允许创建子 Untyped 或物理页，保留内存属性与内容。
        /// 新建的 `IrqHandler`、`IpiSignal` 和 `AsidPool` 可以移动或删除。
        /// 配置成功后才可使用、复制或经 IPC 传递这些能力。
        /// 错误回复时不会交付本批能力。
        ///
        /// 错误：
        ///
        /// - `IllegalOperation`：方法编号无效，或本核未提供请求的硬件调试或 PMU 上下文。
        /// - `TruncatedMessage`：不足七个消息字，或缺少目标 `CNode` 能力。
        /// - `InvalidArgument`：对象类型无效、可变对象过小，或内存属性不允许创建该类型。
        /// - `RangeError`：对象参数、对齐、寻址深度、起始槽或对象数量越界。
        /// - `FailedLookup`：目标 `CNode` 的寻址失败，或解析结果不是 `CNode`。
        /// - `DeleteFirst`：目标连续槽中有非空槽。
        /// - `NotEnoughMemory`：Untyped 的剩余空间不足，MR0 为对齐前的剩余字节数。
        ///
        /// 调用目标与附带能力的查找故障遵循 [`Syscall::Call`](crate::Syscall::Call) 的约定。
        /// 创建耗时随对象数量和初始化量增长。大块清零期间允许抢占，
        /// 不能把对象数量上限解释为固定的完成时间。
        /// 抢占时，内核会临时占用物理区间和第一个目标槽。
        /// 其他调用可删除该预留，也可以在游标之后继续分配。
        /// 销毁发起线程也会解除其预留。
        Retype = 1,
    }
}

impl UntypedOp {
    /// 子 Untyped 的最大精确长度，单位为字节。编码以八字节为单位，占 34 位。
    pub const MAX_EXACT_SIZE: u64 = ((1 << 34) - 1) * u64::SZ_8;

    /// 单次重类型化可创建的对象数量上限。超过上限的批次须拆分调用。
    pub const MAX_OBJECTS: u64 = 256;
}
