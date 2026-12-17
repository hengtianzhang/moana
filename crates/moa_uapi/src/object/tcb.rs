// SPDX-License-Identifier: Apache-2.0
//! 线程控制方法。

use moa_bitflags::bitflags;
use moa_types::{newtype, repr_enum};

newtype! {
    /// 线程优先级，合法范围为 0–255，数值越大优先级越高。
    ///
    /// 构造时不截断，由内核按完整消息字及授权 TCB 的 MCP 检查。
    pub struct Priority(u64);
}

impl Priority {
    /// 最高线程优先级。
    pub const MAX: Self = Self::from(255);
    /// 最低线程优先级。
    pub const MIN: Self = Self::from(0);
}

bitflags! {
    /// `ReadRegisters` 的控制位，未知位由内核忽略。
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
    pub struct ReadRegistersFlags: u64 {
        /// 读取前挂起目标线程。
        const SUSPEND_SOURCE = 1;
    }
}

bitflags! {
    /// `WriteRegisters` 的控制位，未知位由内核忽略。
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
    pub struct WriteRegistersFlags: u64 {
        /// 写入后恢复目标线程。
        const RESUME_TARGET = 1;
    }
}

bitflags! {
    /// `CopyRegisters` 的控制位，未知位由内核忽略。
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
    pub struct CopyRegistersFlags: u64 {
        /// 复制前挂起源线程。
        const SUSPEND_SOURCE = 1;
        /// 复制后恢复目标线程。
        const RESUME_TARGET = 1 << 1;
    }
}

repr_enum! {
    /// [`Tcb`](crate::Tcb) 能力接受的方法编号。
    ///
    /// 通过 [`Syscall::Call`](crate::Syscall::Call) 调用，目标能力位于 `x0`。
    /// 原型描述语义参数，不提供调用函数。MR0–MR3 位于 `x2`–`x5`，
    /// MR4 起位于调用线程 IPC buffer 的同下标 `msg` 槽。
    /// 回复 label 为 [`ErrorCode`](crate::ErrorCode)，`x0` 为零；
    /// 成功回复除明确列出的 MR 外为空，不返回能力。失败时结果值无效，MR 保存错误详情。
    /// 未知或平台不支持的 label 返回 `IllegalOperation`，参数不足返回 `TruncatedMessage`。
    /// 所有整数参数均按完整消息字检查，不能先窄化后检查。
    ///
    /// 允许空能力的参数仍占一个附带能力位置，应填写能解析到空槽的 `CPtr`；
    /// 不省略该位置，也不把数字零本身当作特殊的空能力编码。
    /// 普通、超时和调试故障端点接受空能力以停用；非空时要求 Endpoint 的 Write 权限，
    /// 并具有 Grant 或 `GrantReply` 之一。
    ///
    /// 配置对象引用可能涉及旧能力删除与调度队列调整，不承诺固定完成时间。
    pub enum TcbOp: u64, start = 1, step = 1 {
        /// 配置挂起线程的能力空间、地址空间、IPC buffer 和入口寄存器。
        ///
        /// ```text
        /// pub fn tcb_configure(tcb: Cap<Tcb>, cnode: Cap<CNode>, cnode_data: CapData,
        ///     vspace: Cap<VSpace>, ipc_buffer: u64, buffer_frame: Cap<Frame>,
        ///     sp: u64, pc: u64, arg0: u64) -> ErrorCode;
        /// ```
        ///
        /// 请求为 `MessageInfo::with_caps(1, 3, 5)`。
        /// 附带能力 0–2 为 `cnode`、`vspace`、`buffer_frame`。
        /// MR0–MR4 依次为 `cnode_data`、`ipc_buffer`、`sp`、`pc`、`arg0`。
        /// `arg0` 写入 x0。调用者负责安排入口所需的代码、栈和其他映射。
        /// 能力及缓冲区参数遵循 [`SetCNode`](Self::SetCNode)、
        /// [`SetVSpace`](Self::SetVSpace) 和 [`SetIpcBuffer`](Self::SetIpcBuffer) 的约定。
        /// 目标须处于挂起状态，否则返回 `IllegalOperation`。
        /// 通过 [`Resume`](Self::Resume) 启动已配置的线程。
        Configure,
        /// 设置线程的 `CSpace` 根能力。
        ///
        /// ```text
        /// pub fn tcb_set_cnode(tcb: Cap<Tcb>, cnode: Cap<CNode>, cnode_data: CapData) -> ErrorCode;
        /// ```
        ///
        /// 请求为 `MessageInfo::with_caps(2, 1, 1)`。
        /// MR0 为 `cnode_data`，附带能力 0 为 `cnode`。
        /// `cnode_data` 为零时保留源 guard，否则按 `CapData` 设置内部根能力的 guard。
        /// `CNode` 无效、guard 位数越界或无法派生时返回 `IllegalOperation`。
        SetCNode,
        /// 设置线程的 `VSpace` 根能力。
        ///
        /// ```text
        /// pub fn tcb_set_vspace(tcb: Cap<Tcb>, vspace: Cap<VSpace>) -> ErrorCode;
        /// ```
        ///
        /// 请求为 `MessageInfo::with_caps(3, 1, 0)`，附带能力 0 为 `vspace`。
        /// `VSpace` 无效或未分配 ASID 时返回 `IllegalOperation`。
        /// 调用者须保证已有 IPC buffer 在新 `VSpace` 中仍对应同一 Frame 和偏移，
        /// 或通过 [`SetIpcBuffer`](Self::SetIpcBuffer) 调整绑定。
        SetVSpace,
        /// 设置内核访问 IPC buffer 所需的 Frame 与用户虚拟地址。
        ///
        /// ```text
        /// pub fn tcb_set_ipc_buffer(tcb: Cap<Tcb>, ipc_buffer: u64,
        ///     buffer_frame: Cap<Frame>) -> ErrorCode;
        /// ```
        ///
        /// 请求为 `MessageInfo::with_caps(4, 1, 1)`。
        /// MR0 为 `ipc_buffer`，附带能力 0 为 `buffer_frame`。
        /// 非零地址须按 1 KiB 对齐，Frame 必须为普通内存；
        /// 内核使用该地址的页内偏移访问所给 Frame，不替用户建立或核对页表映射。
        /// 调用者须把同一 Frame 映射到目标线程的该地址，并初始化 [`IpcBuffer`](crate::IpcBuffer)。
        /// `ipc_buffer` 为零停用缓冲区，此时仍需提供附带能力位置，但不使用其对象。
        /// Frame 的 Read 权限允许内核读取发送数据，Read 和 Write 都具有时才能接收写入。
        /// 不设置用户态 TLS 中保存的 buffer 指针，也不清零内存。
        /// 地址未对齐返回 `AlignmentError`，非 Frame 或设备 Frame 返回 `IllegalOperation`。
        SetIpcBuffer,
        /// 设置线程优先级。
        ///
        /// ```text
        /// pub fn tcb_set_priority(tcb: Cap<Tcb>, authority: Cap<Tcb>,
        ///     prio: Priority) -> ErrorCode;
        /// ```
        ///
        /// 请求为 `MessageInfo::with_caps(5, 1, 1)`，MR0 为 `prio`，附带能力 0 为 `authority`。
        /// 上限取 authority 的 MCP，不取目标 TCB 的 MCP；不会修改 MCP。
        /// authority 不是 TCB 返回 `InvalidCapability`，优先级越界返回 `RangeError`。
        SetPriority,
        /// 设置线程的最大可控优先级 MCP。
        ///
        /// ```text
        /// pub fn tcb_set_mc_priority(tcb: Cap<Tcb>, authority: Cap<Tcb>,
        ///     mcp: Priority) -> ErrorCode;
        /// ```
        ///
        /// 请求为 `MessageInfo::with_caps(6, 1, 1)`，MR0 为 `mcp`，附带能力 0 为 `authority`。
        /// 上限取 authority 的 MCP，不自动降低目标线程的当前优先级。
        /// authority 不是 TCB 返回 `InvalidCapability`，MCP 越界返回 `RangeError`。
        SetMcPriority,
        /// 设置普通故障端点，同时作为调试故障的备用端点。
        ///
        /// ```text
        /// pub fn tcb_set_fault_endpoint(tcb: Cap<Tcb>, fault_ep: Cap<Endpoint>) -> ErrorCode;
        /// ```
        ///
        /// 请求为 `MessageInfo::with_caps(7, 1, 0)`，附带能力 0 为 `fault_ep`。
        /// 接受空能力以停用；非空时遵循故障端点的权限要求，否则返回 `InvalidCapability`。
        SetFaultEndpoint,
        /// 设置超时故障端点。
        ///
        /// ```text
        /// pub fn tcb_set_timeout_endpoint(tcb: Cap<Tcb>, timeout_ep: Cap<Endpoint>) -> ErrorCode;
        /// ```
        ///
        /// 请求为 `MessageInfo::with_caps(8, 1, 0)`，附带能力 0 为 `timeout_ep`。
        /// 非空时遵循故障端点的权限要求，否则返回 `InvalidCapability`。
        /// 接受空能力以停用超时故障投递。超时端点能力撤销后也停止投递。
        /// 配置本身不发出故障，也不充值预算。
        SetTimeoutEndpoint,
        /// 设置调试故障端点。
        ///
        /// `pub fn tcb_set_debug_endpoint(tcb: Cap<Tcb>, debug_ep: Cap<Endpoint>) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::with_caps(9, 1, 0)`，附带能力 0 为 `debug_ep`。
        /// 非空时遵循故障端点的权限要求，否则返回 `InvalidCapability`。
        /// 接受空能力以恢复普通故障投递。调试端点能力撤销后也使用普通故障端点。
        SetDebugEndpoint,
        /// 读取目标线程指定范围的寄存器。
        ///
        /// ```text
        /// pub fn tcb_read_registers(tcb: Cap<Tcb>, flags: ReadRegistersFlags,
        ///     start: u64, count: u64) -> (ErrorCode, u64);
        /// ```
        ///
        /// 请求为 `MessageInfo::new(10, 3)`，MR0–MR2 依次为 `flags`、`start`、`count`。
        /// `start` 是 [`UserContext`](crate::UserContext) 中的字下标，范围包含槽 34 时照常传输。
        /// 空范围或越界返回 `InvalidArgument`，读取当前调用线程返回 `IllegalOperation`。
        /// 内核把选定的现场字写入调用线程 IPC buffer 的 `msg[start..start + count]`。
        /// 缺少可写缓冲区返回 `TruncatedMessage`。成功回复不含消息字，标准库返回 `count`。
        /// `SUSPEND_SOURCE` 在读取前挂起目标，未设置时保持目标等待或运行状态。
        ReadRegisters,
        /// 写入目标线程指定范围的寄存器。
        ///
        /// ```text
        /// pub fn tcb_write_registers(tcb: Cap<Tcb>, flags: WriteRegistersFlags,
        ///     start: u64, count: u64) -> ErrorCode;
        /// ```
        ///
        /// 请求为 `MessageInfo::new(11, 3)`，MR0–MR2 依次为 `flags`、`start`、`count`。
        /// 内核从调用线程 IPC buffer 的 `msg[start..start + count]` 读取同下标的现场字。
        /// 范围覆盖槽 34 时，该字也会写入现场。
        /// 无效范围返回 `InvalidArgument`，非空写入缺少可读缓冲区返回 `TruncatedMessage`。
        /// 空范围只处理恢复标志，无需缓冲区。成功回复不含消息字。
        /// 写入自身返回 `IllegalOperation`，内核清理受限寄存器位。
        WriteRegisters,
        /// 在内核内复制两个线程的同一段寄存器。
        ///
        /// ```text
        /// pub fn tcb_copy_registers(tcb: Cap<Tcb>, source: Cap<Tcb>,
        ///     flags: CopyRegistersFlags, start: u64, count: u64) -> ErrorCode;
        /// ```
        ///
        /// 请求为 `MessageInfo::with_caps(12, 1, 3)`，附带能力 0 为 `source`。
        /// MR0–MR2 依次为 `flags`、`start`、`count`。
        /// 范围按 [`UserContext`](crate::UserContext) 的字编号解释，覆盖槽 34 时照常复制。
        /// 空范围或源和目标相同时只处理挂起与恢复标志。源和目标均可为调用线程。
        /// 复制后内核按目标线程规则清理受限寄存器位。浮点现场单独维护。
        /// 无效范围返回 `InvalidArgument`，source 不是 TCB 返回 `InvalidCapability`。
        CopyRegisters,
        /// 挂起线程并取消它当前的 IPC 等待。
        ///
        /// `pub fn tcb_suspend(tcb: Cap<Tcb>) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(13, 0)`。重复挂起允许成功。
        /// 可挂起自身，之后必须由其他线程恢复；不删除 TCB 或其能力。
        Suspend,
        /// 取消线程的阻塞并使其进入可运行状态。
        ///
        /// `pub fn tcb_resume(tcb: Cap<Tcb>) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(14, 0)`。已运行时不重复重启。
        /// 阻塞的 IPC 被取消，不是伪造一次 IPC 成功；要真正运行仍需要有效预算和调度资格。
        Resume,
        /// 把通知对象绑定到线程，以便唤醒它的 Endpoint 接收等待。
        ///
        /// `pub fn tcb_bind_notification(tcb: Cap<Tcb>, ntfn: Cap<Notification>) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::with_caps(15, 1, 0)`，附带能力 0 为 `ntfn`。
        /// 要求 Notification 的 Read 权限；线程尚无绑定通知，对象尚无绑定线程或接收等待者。
        /// 任何条件不满足均返回 `IllegalOperation`；已经累积信号的对象仍可绑定。
        /// 此绑定独立于 Notification–SC 绑定，不会打断线程的 Call 回复等待。
        BindNotification,
        /// 解除线程的通知对象绑定。
        ///
        /// `pub fn tcb_unbind_notification(tcb: Cap<Tcb>) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(16, 0)`。
        /// 没有绑定时返回 `IllegalOperation`；不清除通知中已累积的 badge 或它绑定的 SC。
        UnbindNotification,
    }
}
