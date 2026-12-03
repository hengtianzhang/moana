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
    /// TCB 状态标志，未知位由内核忽略。
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
    pub struct TcbFlags: u64 {
        /// 禁止线程使用浮点与 SIMD 单元，相关指令触发用户故障。
        const FPU_DISABLED = 1;
    }
}

bitflags! {
    /// ReadRegisters 的控制位，未知位由内核忽略。
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
    pub struct ReadRegistersFlags: u64 {
        /// 读取前挂起目标线程。
        const SUSPEND_SOURCE = 1;
    }
}

bitflags! {
    /// WriteRegisters 的控制位，未知位由内核忽略。
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
    pub struct WriteRegistersFlags: u64 {
        /// 写入后恢复目标线程。
        const RESUME_TARGET = 1;
    }
}

bitflags! {
    /// CopyRegisters 的控制位，未知位由内核忽略。
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
    pub struct CopyRegistersFlags: u64 {
        /// 复制前挂起源线程。
        const SUSPEND_SOURCE = 1;
        /// 复制后恢复目标线程。
        const RESUME_TARGET = 1 << 1;
        /// 复制 [`UserContext::frame`](crate::UserContext::frame) 的全部 17 个字。
        const TRANSFER_FRAME = 1 << 2;
        /// 复制 [`UserContext::integer`](crate::UserContext::integer) 的全部寄存器，
        /// 包含 `TPIDR_EL0` 和 `TPIDRRO_EL0`。
        const TRANSFER_INTEGER = 1 << 3;
    }
}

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

/// 一个硬件断点的语义结果，消息中的五个字按 `GetBreakpoint` 规定编码。
///
/// 此 Rust 结构不直接覆盖消息内存，`enabled` 在消息中占一个完整的 64 位字。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Breakpoint {
    /// 被监视的虚拟地址。
    pub vaddr: u64,
    /// 断点种类。
    pub kind: BreakpointType,
    /// 数据观察范围的字节数；指令断点为零。
    pub size: u64,
    /// 匹配的访问类型。
    pub access: BreakpointAccess,
    /// 断点是否启用。
    pub enabled: bool,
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
    /// 允许空能力的参数仍占一个附带能力位置，应填写能解析到空槽的 CPtr；
    /// 不省略该位置，也不把数字零本身当作特殊的空能力编码。
    /// 普通故障和超时端点接受空能力以停用；非空时要求 Endpoint 的 Write 权限，
    /// 并具有 Grant 或 GrantReply 之一。
    ///
    /// 配置对象引用可能涉及旧能力删除与调度队列调整，不承诺固定完成时间。
    /// 硬件断点方法的编号不随平台变化；可用槽数量由运行平台决定。
    pub enum TcbOp: u64, start = 1, step = 1 {
        /// 同时设置线程的 CSpace、VSpace 和 IPC buffer。
        ///
        /// `pub fn tcb_configure(tcb: Cap<Tcb>, cspace_root: Cap<CNode>, cspace_data: CapData,
        /// vspace_root: Cap<VSpace>, vspace_data: u64, buffer: u64,
        /// buffer_frame: Cap<Frame>) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(1, 0, 3, 3)`。
        /// MR0–MR2 为 `cspace_data`、`vspace_data`、`buffer`；
        /// 附带能力 0–2 为 `cspace_root`、`vspace_root`、`buffer_frame`。
        /// `cspace_data` 为零时保留源 guard，否则按 CapData 设置内部根能力的 guard。
        /// `vspace_data` 在 AArch64 上忽略，调用者填零；VSpace 须已分配 ASID。
        /// buffer 的地址、Frame 和停用规则同 [`SetIpcBuffer`](Self::SetIpcBuffer)。
        /// 不设置故障端点、寄存器、优先级或 SC，也不恢复线程。
        /// CSpace 或 VSpace 无效、正在删除或无法派生时返回 `IllegalOperation`；
        /// buffer 对齐错误返回 `AlignmentError`，非法 buffer Frame 返回 `IllegalOperation`。
        Configure,
        /// 设置普通故障端点以及 CSpace、VSpace 根能力。
        ///
        /// `pub fn tcb_set_space(tcb: Cap<Tcb>, fault_ep: Cap<Endpoint>,
        /// cspace_root: Cap<CNode>, cspace_data: CapData, vspace_root: Cap<VSpace>,
        /// vspace_data: u64) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(2, 0, 3, 2)`。
        /// MR0、MR1 为 `cspace_data`、`vspace_data`；
        /// 附带能力 0–2 为 `fault_ep`、`cspace_root`、`vspace_root`。
        /// 根能力与附加数据规则同 [`Configure`](Self::Configure)，不修改 IPC buffer。
        /// fault_ep 不满足故障端点要求时返回 `InvalidCapability`。
        SetSpace,
        /// 设置内核访问 IPC buffer 所需的 Frame 与用户虚拟地址。
        ///
        /// `pub fn tcb_set_ipc_buffer(tcb: Cap<Tcb>, buffer: u64,
        /// buffer_frame: Cap<Frame>) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(3, 0, 1, 1)`，MR0 为 `buffer`，附带能力 0 为 `buffer_frame`。
        /// 非零地址须按 1 KiB 对齐，Frame 必须为普通内存；
        /// 内核使用该地址的页内偏移访问所给 Frame，不替用户建立或核对页表映射。
        /// 调用者须把同一 Frame 映射到目标线程的该地址，并初始化 [`IpcBuffer`](crate::IpcBuffer)。
        /// buffer 为零停用缓冲区，此时仍需提供附带能力位置，但不使用其对象。
        /// Frame 的 Read 权限允许内核读取发送数据，Read 和 Write 都具有时才能接收写入。
        /// 不设置用户态 TLS 中保存的 buffer 指针，也不清零内存。
        /// 地址未对齐返回 `AlignmentError`，非 Frame 或设备 Frame 返回 `IllegalOperation`。
        SetIpcBuffer,
        /// 设置线程优先级。
        ///
        /// `pub fn tcb_set_priority(tcb: Cap<Tcb>, authority: Cap<Tcb>, prio: Priority) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(4, 0, 1, 1)`，MR0 为 `prio`，附带能力 0 为 `authority`。
        /// 上限取 authority 的 MCP，不取目标 TCB 的 MCP；不会修改 MCP。
        /// authority 不是 TCB 返回 `InvalidCapability`，优先级越界返回 `RangeError`。
        SetPriority,
        /// 设置线程的最大可控优先级 MCP。
        ///
        /// `pub fn tcb_set_mc_priority(tcb: Cap<Tcb>, authority: Cap<Tcb>, mcp: Priority) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(5, 0, 1, 1)`，MR0 为 `mcp`，附带能力 0 为 `authority`。
        /// 上限取 authority 的 MCP，不自动降低目标线程的当前优先级。
        /// authority 不是 TCB 返回 `InvalidCapability`，MCP 越界返回 `RangeError`。
        SetMcPriority,
        /// 设置 MCP、优先级、调度上下文和普通故障端点。
        ///
        /// `pub fn tcb_set_sched_params(tcb: Cap<Tcb>, authority: Cap<Tcb>, mcp: Priority,
        /// prio: Priority, sc: Cap<SchedContext>, fault_ep: Cap<Endpoint>) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(6, 0, 3, 2)`，MR0、MR1 为 `mcp`、`prio`；
        /// 附带能力 0–2 为 `authority`、`sc`、`fault_ep`。
        /// 两个优先级分别检查 authority 的 MCP，不要求 `prio <= mcp`。
        /// sc 为空时解除目标线程的 SC，但不能用此方式解除调用线程自己的 SC。
        /// 非空 SC 可保持原绑定；更换时，目标 TCB 和新 SC 都须先解除各自原有线程绑定。
        /// 已阻塞线程还要求 SC 具有足够的可用预算。
        /// authority、sc 或 fault_ep 类型或权限错误返回 `InvalidCapability`；
        /// 优先级越界返回 `RangeError`，绑定条件不满足返回 `IllegalOperation`。
        SetSchedParams,
        /// 设置超时故障端点。
        ///
        /// `pub fn tcb_set_timeout_endpoint(tcb: Cap<Tcb>, timeout_ep: Cap<Endpoint>) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(7, 0, 1, 0)`，附带能力 0 为 `timeout_ep`。
        /// 接受空能力以停用；非空时遵循故障端点的权限要求，否则返回 `InvalidCapability`。
        /// 配置本身不发出故障，也不充值预算。
        SetTimeoutEndpoint,
        /// 读取目标线程的寄存器前缀。
        ///
        /// `pub fn tcb_read_registers(tcb: Cap<Tcb>, flags: ReadRegistersFlags,
        /// count: u64, regs: &mut UserContext) -> (ErrorCode, u64);`
        ///
        /// 请求为 `MessageInfo::new(8, 0, 0, 2)`，MR0、MR1 为 `flags`、`count`。
        /// `count` 为 1–36，越界返回 `RangeError`；读取当前调用线程返回 `IllegalOperation`。
        /// 成功 MR0 起先按 `regs.frame`、再按 `regs.integer` 的字段顺序返回前缀；
        /// 原型第二个返回值 `read` 取回复 `nr_mrs`，调用桩只更新 `regs` 的此前缀。
        /// 没有可写 IPC buffer 时最多返回四个字，不保证返回请求的全部寄存器。
        /// SUSPEND_SOURCE 在读取前挂起目标；未设置时不改变目标的等待或运行状态。
        ReadRegisters,
        /// 写入目标线程的寄存器前缀。
        ///
        /// `pub fn tcb_write_registers(tcb: Cap<Tcb>, flags: WriteRegistersFlags,
        /// count: u64, regs: &UserContext) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(9, 0, 0, 2 + count)`，MR0、MR1 为 `flags`、`count`；
        /// MR2 起先按 `regs.frame`、再按 `regs.integer` 的字段顺序传输前 `count` 个字；
        /// 调用桩要求 `count <= UserContext::WORDS`。
        /// 内核先检查消息是否含 `count` 个值，不足返回 `TruncatedMessage`；
        /// 对直接构造的较长消息，最多写入前 36 个寄存器，忽略多出的值。
        /// count 为零不写寄存器，但仍处理 RESUME_TARGET。
        /// 写入自身返回 `IllegalOperation`；内核清理受限寄存器位，不返回这些位的写入错误。
        WriteRegisters,
        /// 在内核内按组选取并复制两个线程的寄存器。
        ///
        /// `pub fn tcb_copy_registers(tcb: Cap<Tcb>, source: Cap<Tcb>,
        /// flags: CopyRegistersFlags) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(10, 0, 1, 1)`，MR0 为 `flags`，附带能力 0 为 `source`。
        /// TRANSFER_FRAME 选择 [`UserContext::frame`](crate::UserContext::frame)，
        /// TRANSFER_INTEGER 选择 [`UserContext::integer`](crate::UserContext::integer)。
        /// 按所选结构体的全部字段复制，不传输浮点现场。
        /// 两位都未设置时只执行挂起与恢复控制；源和目标可以相同，也可以是调用线程。
        /// 复制的受限寄存器位仍按目标线程规则清理。
        /// source 不是 TCB 返回 `InvalidCapability`，耗时受选择的寄存器组限制。
        CopyRegisters,
        /// 挂起线程并取消它当前的 IPC 等待。
        ///
        /// `pub fn tcb_suspend(tcb: Cap<Tcb>) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(11, 0, 0, 0)`。重复挂起允许成功。
        /// 可挂起自身，之后必须由其他线程恢复；不删除 TCB 或其能力。
        Suspend,
        /// 取消线程的阻塞并使其进入可运行状态。
        ///
        /// `pub fn tcb_resume(tcb: Cap<Tcb>) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(12, 0, 0, 0)`。已运行时不重复重启。
        /// 阻塞的 IPC 被取消，不是伪造一次 IPC 成功；要真正运行仍需要有效预算和调度资格。
        Resume,
        /// 把通知对象绑定到线程，以便唤醒它的 Endpoint 接收等待。
        ///
        /// `pub fn tcb_bind_notification(tcb: Cap<Tcb>, ntfn: Cap<Notification>) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(13, 0, 1, 0)`，附带能力 0 为 `ntfn`。
        /// 要求 Notification 的 Read 权限；线程尚无绑定通知，对象尚无绑定线程或接收等待者。
        /// 任何条件不满足均返回 `IllegalOperation`；已经累积信号的对象仍可绑定。
        /// 此绑定独立于 Notification–SC 绑定，不会打断线程的 Call 回复等待。
        BindNotification,
        /// 解除线程的通知对象绑定。
        ///
        /// `pub fn tcb_unbind_notification(tcb: Cap<Tcb>) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(14, 0, 0, 0)`。
        /// 没有绑定时返回 `IllegalOperation`；不清除通知中已累积的 badge 或它绑定的 SC。
        UnbindNotification,
        /// 先清除指定标志，再设置指定标志。
        ///
        /// `pub fn tcb_set_flags(tcb: Cap<Tcb>, clear: TcbFlags, set: TcbFlags)
        /// -> (ErrorCode, TcbFlags);`
        ///
        /// 请求为 `MessageInfo::new(15, 0, 0, 2)`，MR0、MR1 为 `clear`、`set`。
        /// 成功回复 MR0 为新的 flags；同一位同时出现在 clear 和 set 中时，set 生效。
        /// 未知位忽略。改变 FPU_DISABLED 可能涉及浮点现场的保存与恢复。
        SetFlags,
        /// 设置硬件指令断点或数据观察点。
        ///
        /// `pub fn tcb_set_breakpoint(tcb: Cap<Tcb>, bp: u64, vaddr: u64,
        /// kind: BreakpointType, size: u64, access: BreakpointAccess) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(16, 0, 0, 5)`。
        /// MR0–MR4 为 `bp`、`vaddr`、`kind`、`size`、`access`。
        /// 编号先排列指令断点，再排列数据观察点，各组数量取运行 CPU 的能力。
        /// 指令断点使用 Instruction、size 为零、access 为 Read；
        /// 数据观察点使用 Data，size 为 1、2、4 或 8 字节，地址按 size 对齐。
        /// 其他种类、地址或访问参数无效返回 `InvalidArgument`，未对齐返回 `AlignmentError`，
        /// 编号越界返回 `RangeError`，不支持硬件调试时返回 `IllegalOperation`。
        SetBreakpoint,
        /// 读取一个硬件断点的设置。
        ///
        /// `pub fn tcb_get_breakpoint(tcb: Cap<Tcb>, bp: u64) -> (ErrorCode, Breakpoint);`
        ///
        /// 请求为 `MessageInfo::new(17, 0, 0, 1)`，MR0 为 `bp`。
        /// 成功回复 MR0–MR4 为 `vaddr`、`kind`、`size`、`access`、`enabled`；
        /// enabled 编码为 0 或 1，须有可写 IPC buffer 才能取得 MR4。
        /// 回复数量不足五个字时不能构造完整 Breakpoint 结果。
        /// 编号越界返回 `RangeError`，不支持硬件调试返回 `IllegalOperation`。
        GetBreakpoint,
        /// 停用并清除一个硬件断点。
        ///
        /// `pub fn tcb_unset_breakpoint(tcb: Cap<Tcb>, bp: u64) -> ErrorCode;`
        ///
        /// 请求为 `MessageInfo::new(18, 0, 0, 1)`，MR0 为 `bp`。
        /// 编号越界返回 `RangeError`，不支持硬件调试返回 `IllegalOperation`。
        UnsetBreakpoint,
        /// 设置单步执行的指令数量。
        ///
        /// `pub fn tcb_configure_single_step(tcb: Cap<Tcb>, bp: u64, n_insns: u64)
        /// -> (ErrorCode, bool);`
        ///
        /// 请求为 `MessageInfo::new(19, 0, 0, 2)`，MR0、MR1 为 `bp`、`n_insns`。
        /// n_insns 为零停用单步，否则在相应指令数量后产生调试故障；此操作不恢复线程。
        /// AArch64 使用独立单步机制，忽略 bp，调用者填零。
        /// 成功回复 MR0 为 `bp_was_consumed`，AArch64 固定为零，表示不消耗断点槽。
        /// 不支持硬件调试返回 `IllegalOperation`。
        ConfigureSingleStep,
    }
}
