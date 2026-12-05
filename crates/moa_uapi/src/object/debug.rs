// SPDX-License-Identifier: Apache-2.0
//! 调试上下文的绑定、断点、观察点及单步操作。

use moa_types::{newtype, repr_enum};

use crate::{Cap, Frame};

repr_enum! {
    /// 断点或调试故障的种类。
    pub enum BreakpointType: u64, start = 0, step = 1 {
        /// 数据观察点。
        Data,
        /// 指令断点。
        Instruction,
        /// 按指令条数停止的单步调试。
        SingleStep,
        /// 软件断点请求；不接受作为 SetBreakpoint 的种类。
        SoftwareBreakRequest,
    }
}

repr_enum! {
    /// 数据观察点匹配的访问类型。
    pub enum BreakpointAccess: u64, start = 0, step = 1 {
        /// 读取。
        Read,
        /// 写入。
        Write,
        /// 读取或写入。
        ReadWrite,
    }
}

/// 数据观察点监视的字节数。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(transparent)]
pub struct BreakpointSize(u64);

impl BreakpointSize {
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

newtype! {
    /// 一个调试上下文内的断点标识，由 `SetBreakpoint` 返回。
    pub struct BreakpointId(u64);
}

impl BreakpointId {
    /// 调试故障没有对应的断点配置，消息字为零。
    pub const NONE: Self = Self::from(0);

    /// 是否没有对应的断点配置。
    #[inline]
    pub const fn is_none(self) -> bool {
        self.value() == Self::NONE.value()
    }
}

/// 向调试上下文配置的一个断点、观察点或单步请求。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BreakpointSpec {
    /// 硬件指令断点。
    Instruction {
        /// 指令地址。
        addr: u64,
    },
    /// 硬件数据观察点。
    Data {
        /// 数据起始地址。
        addr: u64,
        /// 监视的字节数。
        size: BreakpointSize,
        /// 匹配的访问类型。
        access: BreakpointAccess,
    },
    /// 执行指定条数指令后触发调试故障。
    SingleStep {
        /// 恢复后要执行的指令条数。
        count: u64,
    },
    /// 由内核安装的 `AArch64` 软件断点。
    Software {
        /// 指令地址。
        addr: u64,
        /// 映射到指令地址且带读写权限的代码 Frame。
        frame: Cap<Frame>,
    },
}

/// 通过 `GetBreakpoint` 读取的配置和启用状态。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BreakpointState {
    /// 已安装的硬件指令断点。
    Instruction {
        /// 指令地址。
        addr: u64,
    },
    /// 已安装的数据观察点。
    Data {
        /// 数据起始地址。
        addr: u64,
        /// 监视的字节数。
        size: BreakpointSize,
        /// 匹配的访问类型。
        access: BreakpointAccess,
    },
    /// 单步状态。
    SingleStep {
        /// 剩余指令数，零表示已停止单步。
        remaining: u64,
    },
    /// 已安装的软件断点。
    Software {
        /// 指令地址。
        addr: u64,
    },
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
        /// 无参数。解除绑定并恢复已安装的软件断点，保留硬件配置和单步设置。
        /// 未绑定时返回 `IllegalOperation`。
        Unbind,
        /// 设置硬件指令断点、数据观察点、单步或软件断点。
        ///
        /// ```text
        /// pub fn debug_set_breakpoint(debug: Cap<DebugContext>,
        ///     spec: &BreakpointSpec) -> (ErrorCode, BreakpointId);
        /// ```
        ///
        /// 标签为 3，MR0 为 [`BreakpointType`]。指令断点的 MR1 为指令地址。
        /// 数据观察点的 MR1–MR3 为地址、大小、访问类型，支持 1、2、4 或 8 字节。
        /// 单步的 MR1 为非零指令条数。重复设置单步会用原 ID 重新计数。
        /// 软件断点的 MR0 为 SoftwareBreakRequest，MR1 为指令地址。
        /// Cap0 为映射到该地址的 Frame，须有读写权限且属于本核私有 RAM。
        /// 内核写入 BRK 并保留原指令，清除断点时恢复仍匹配的指令。
        /// 本核最多同时安装 32 个软件断点。
        /// 成功回复 MR0 为非零断点 ID。硬件槽用完时返回 `ResourceBusy`。
        /// 指令地址须按 4 字节对齐，观察点地址须按大小对齐。
        SetBreakpoint,
        /// 读取断点、观察点或单步的当前设置。
        ///
        /// ```text
        /// pub fn debug_get_breakpoint(debug: Cap<DebugContext>,
        ///     id: BreakpointId) -> (ErrorCode, BreakpointState);
        /// ```
        ///
        /// 请求为 `MessageInfo::new(4, 1)`，MR0 为 ID。无效 ID 返回 `InvalidArgument`。
        /// 回复 MR0–MR4 为种类、地址或剩余步数、大小、访问类型、启用状态。
        /// 大小和访问类型仅适用于数据观察点，其余情况为零。
        /// 启用状态编码为 0 或 1，须有可写 IPC buffer 才能取得 MR4。
        GetBreakpoint,
        /// 停用并清除配置，释放该 ID。
        ///
        /// `pub fn debug_unset_breakpoint(debug: Cap<DebugContext>, id: BreakpointId) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(5, 1)`，MR0 为 ID。无效 ID 返回 `InvalidArgument`。
        UnsetBreakpoint,
    }
}
