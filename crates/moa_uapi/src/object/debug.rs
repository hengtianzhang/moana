// SPDX-License-Identifier: Apache-2.0
//! 调试上下文的绑定、断点、观察点及单步操作。

use moa_types::repr_enum;

repr_enum! {
    /// 断点或调试故障的种类。
    pub enum BreakpointType: u64, start = 0, step = 1 {
        /// 数据观察点。
        Data,
        /// 指令断点。
        Instruction,
        /// 单步故障；不接受作为 SetBreakpoint 的种类。
        SingleStep,
        /// 软件断点请求；不接受作为 SetBreakpoint 的种类。
        SoftwareBreakRequest,
    }
}

repr_enum! {
    /// 数据观察点匹配的访问类型。
    pub enum BreakpointAccess: u64, start = 0, step = 1 {
        /// 读取；指令断点也固定使用此值。
        Read,
        /// 写入。
        Write,
        /// 读取或写入。
        ReadWrite,
    }
}

/// 指令断点或数据观察点的范围大小。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(transparent)]
pub struct BreakpointSize(u64);

impl BreakpointSize {
    /// 指令断点使用零。已清空的数据观察点也报告零。
    pub const INSN: Self = Self(0);

    /// 监视 1 字节。
    pub const BYTES_1: Self = Self(1);
    /// 监视 2 字节。
    pub const BYTES_2: Self = Self(2);
    /// 监视 4 字节。
    pub const BYTES_4: Self = Self(4);
    /// 监视 8 字节。
    pub const BYTES_8: Self = Self(8);

    /// 返回消息中的字节数。
    #[inline(always)]
    pub const fn value(self) -> u64 {
        self.0
    }
}

/// 一个硬件断点的语义结果，消息中的五个字按 `GetBreakpoint` 规定编码。
///
/// 此 Rust 结构不直接覆盖消息内存，`enabled` 在消息中占一个完整的 64 位字。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Breakpoint {
    /// 被监视的虚拟地址。
    pub vaddr: u64,
    /// 断点种类。
    pub kind: BreakpointType,
    /// 数据观察范围的字节数。指令断点及已清空的数据观察点为零。
    pub size: BreakpointSize,
    /// 匹配的访问类型。
    pub access: BreakpointAccess,
    /// 断点是否启用。
    pub enabled: bool,
}

repr_enum! {
    /// [`DebugContext`](crate::DebugContext) 的方法。未绑定时也可配置调试状态。
    pub enum DebugContextOp: u64, start = 1, step = 1 {
        /// `pub fn debug_bind(debug: Cap<DebugContext>, tcb: Cap<Tcb>) -> ErrorCode;`
        ///
        /// Cap0 为目标 TCB，无消息字。双方都须尚未绑定，否则返回 `IllegalOperation`。
        Bind,
        /// `pub fn debug_unbind(debug: Cap<DebugContext>) -> ErrorCode;`
        ///
        /// 无参数。解除绑定并保留上下文的设置；未绑定时返回 `IllegalOperation`。
        Unbind,
        /// 设置硬件指令断点或数据观察点。
        ///
        /// ```text
        /// pub fn debug_set_breakpoint(debug: Cap<DebugContext>, bp: u64, vaddr: u64,
        ///     kind: BreakpointType, size: BreakpointSize, access: BreakpointAccess) -> ErrorCode;
        /// ```
        ///
        /// 请求为 `MessageInfo::new(3, 5)`。
        /// MR0–MR4 为 `bp`、`vaddr`、`kind`、`size`、`access`。
        /// 编号先排列指令断点，再排列数据观察点。
        /// 各组数量由 [`RootBootInfo::debug_slots`](crate::RootBootInfo::debug_slots) 提供。
        /// 指令断点使用 Instruction、size 为零、access 为 Read；
        /// 数据观察点使用 Data，size 为 1、2、4 或 8 字节，地址按 size 对齐。
        /// 其他种类、地址或访问参数无效返回 `InvalidArgument`，未对齐返回 `AlignmentError`，
        /// 编号越界返回 `RangeError`，不支持硬件调试时返回 `IllegalOperation`。
        SetBreakpoint,
        /// 读取一个硬件断点的设置。
        ///
        /// ```text
        /// pub fn debug_get_breakpoint(debug: Cap<DebugContext>,
        ///     bp: u64) -> (ErrorCode, Breakpoint);
        /// ```
        ///
        /// 请求为 `MessageInfo::new(4, 1)`，MR0 为 `bp`。
        /// 成功回复 MR0–MR4 为 `vaddr`、`kind`、`size`、`access`、`enabled`。
        /// 已清空的数据观察点的 `size` 为零。
        /// enabled 编码为 0 或 1，须有可写 IPC buffer 才能取得 MR4。
        /// 回复数量不足五个字时不能构造完整 Breakpoint 结果。
        /// 编号越界返回 `RangeError`，不支持硬件调试返回 `IllegalOperation`。
        GetBreakpoint,
        /// 停用并清除一个硬件断点。
        ///
        /// `pub fn debug_unset_breakpoint(debug: Cap<DebugContext>, bp: u64) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(5, 1)`，MR0 为 `bp`。
        /// 编号越界返回 `RangeError`，不支持硬件调试返回 `IllegalOperation`。
        UnsetBreakpoint,
        /// 设置单步执行的指令数量。
        ///
        /// ```text
        /// pub fn debug_configure_single_step(debug: Cap<DebugContext>, bp: u64,
        ///     n_insns: u64) -> (ErrorCode, bool);
        /// ```
        ///
        /// 请求为 `MessageInfo::new(6, 2)`，MR0、MR1 为 `bp`、`n_insns`。
        /// n_insns 为零停用单步，否则在相应指令数量后产生调试故障；此操作不恢复线程。
        /// AArch64 使用独立单步机制，忽略 bp，调用者填零。
        /// 成功回复 MR0 为 `bp_was_consumed`，AArch64 固定为零，表示不消耗断点槽。
        /// 不支持硬件调试返回 `IllegalOperation`。
        ConfigureSingleStep,
    }
}
