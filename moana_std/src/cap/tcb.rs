//! TCB 线程配置、调度、寄存器及调试操作，直接按 UAPI 编码并调用 `sys`。
//!
//! 每次调用获取当前线程的 IPC buffer；MR0–MR3 直接通过寄存器传递。
//! 只把其余参数及附带能力写入缓冲区，成功结果按各操作的布局提取。

use core::{ptr, slice};

pub use moa_uapi::{
    Breakpoint, BreakpointAccess, BreakpointType, CopyRegistersFlags, FrameRegisters,
    IntegerRegisters, Priority, ReadRegistersFlags, Tcb, TcbFlags, UserContext,
    WriteRegistersFlags,
};
use moa_uapi::{
    CNode, Cap, CapData, Endpoint, Frame, IpcBuffer, MessageInfo, Notification, SchedContext,
    TcbOp, VSpace,
};

use super::error::{Error, Result, decode_error, decode_status};
use crate::ipc::ipc_buffer;
use crate::sys;

/// 线程的地址空间和 IPC buffer 配置。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TcbConfig {
    /// `CSpace` 根。
    pub cspace: Cap<CNode>,
    /// 根能力的 guard 数据。
    pub cspace_data: CapData,
    /// 已分配 ASID 的 `VSpace` 根。
    pub vspace: Cap<VSpace>,
    /// `VSpace` 数据，`AArch64` 填零。
    pub vspace_data: u64,
    /// 目标线程中的 IPC buffer 地址。
    pub buffer: u64,
    /// 缓冲区后备 Frame。
    pub buffer_frame: Cap<Frame>,
}

/// 同时设置线程的 CSpace、VSpace 和 IPC buffer。
///
/// 请求参数、权限及行为见 [`TcbOp::Configure`]。
/// 不初始化目标缓冲区，也不设置目标线程 TLS 中保存的 IPC buffer 指针。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 调用线程的 TLS 和 IPC buffer 必须就绪，用户指针与内核绑定须指向同一块缓冲区。
/// 调用期间缓冲区须有效、可读写且独占，不得存在冲突的引用或映射别名访问。
/// 配置不得破坏存活的 Rust 内存、引用和线程上下文；返回后上述缓冲区仍须有效。
/// 配置当前线程时须保持回复缓冲区与用户指针一致。
#[inline]
pub unsafe fn tcb_configure(tcb: Cap<Tcb>, config: TcbConfig) -> Result<()> {
    let ptr = ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ptr);
        buffer.set_cap(0, config.cspace);
        buffer.set_cap(1, config.vspace);
        buffer.set_cap(2, config.buffer_frame);
    }
    let info = MessageInfo::new(TcbOp::Configure.value(), 0, 3, 3);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) = unsafe {
        sys::call(
            tcb.erase(),
            info,
            config.cspace_data.value(),
            config.vspace_data,
            config.buffer,
            0,
        )
    };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}

/// 设置普通故障端点以及 CSpace、VSpace 根能力。
///
/// 请求参数、权限及行为见 [`TcbOp::SetSpace`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`tcb_configure`]，调用不得破坏存活的内存与线程上下文。
#[inline]
pub unsafe fn tcb_set_space(
    tcb: Cap<Tcb>,
    fault_ep: Cap<Endpoint>,
    cspace_root: Cap<CNode>,
    cspace_data: CapData,
    vspace_root: Cap<VSpace>,
    vspace_data: u64,
) -> Result<()> {
    let ptr = ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ptr);
        buffer.set_cap(0, fault_ep);
        buffer.set_cap(1, cspace_root);
        buffer.set_cap(2, vspace_root);
    }
    let info = MessageInfo::new(TcbOp::SetSpace.value(), 0, 3, 2);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { sys::call(tcb.erase(), info, cspace_data.value(), vspace_data, 0, 0) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}

/// 设置内核访问 IPC buffer 所需的 Frame 与用户虚拟地址。
///
/// 请求参数、权限及行为见 [`TcbOp::SetIpcBuffer`]。
/// 不初始化目标缓冲区，也不设置目标线程 TLS 中保存的 IPC buffer 指针。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`tcb_configure`]，调用不得破坏存活的内存与线程上下文。
#[inline]
pub unsafe fn tcb_set_ipc_buffer(
    tcb: Cap<Tcb>,
    buffer: u64,
    buffer_frame: Cap<Frame>,
) -> Result<()> {
    let ptr = ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ptr);
        buffer.set_cap(0, buffer_frame);
    }
    let info = MessageInfo::new(TcbOp::SetIpcBuffer.value(), 0, 1, 1);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { sys::call(tcb.erase(), info, buffer, 0, 0, 0) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}

/// 设置线程优先级。
///
/// 请求参数、权限及行为见 [`TcbOp::SetPriority`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`tcb_configure`]，调用不得破坏存活的内存与线程上下文。
#[inline]
pub unsafe fn tcb_set_priority(tcb: Cap<Tcb>, authority: Cap<Tcb>, prio: Priority) -> Result<()> {
    let ptr = ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ptr);
        buffer.set_cap(0, authority);
    }
    let info = MessageInfo::new(TcbOp::SetPriority.value(), 0, 1, 1);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { sys::call(tcb.erase(), info, prio.value(), 0, 0, 0) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}

/// 设置线程的最大可控优先级 MCP。
///
/// 请求参数、权限及行为见 [`TcbOp::SetMcPriority`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`tcb_configure`]，调用不得破坏存活的内存与线程上下文。
#[inline]
pub unsafe fn tcb_set_mc_priority(tcb: Cap<Tcb>, authority: Cap<Tcb>, mcp: Priority) -> Result<()> {
    let ptr = ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ptr);
        buffer.set_cap(0, authority);
    }
    let info = MessageInfo::new(TcbOp::SetMcPriority.value(), 0, 1, 1);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { sys::call(tcb.erase(), info, mcp.value(), 0, 0, 0) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}

/// 设置 MCP、优先级、调度上下文和普通故障端点。
///
/// 请求参数、权限及行为见 [`TcbOp::SetSchedParams`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`tcb_configure`]，调用不得破坏存活的内存与线程上下文。
#[inline]
pub unsafe fn tcb_set_sched_params(
    tcb: Cap<Tcb>,
    authority: Cap<Tcb>,
    mcp: Priority,
    prio: Priority,
    sc: Cap<SchedContext>,
    fault_ep: Cap<Endpoint>,
) -> Result<()> {
    let ptr = ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ptr);
        buffer.set_cap(0, authority);
        buffer.set_cap(1, sc);
        buffer.set_cap(2, fault_ep);
    }
    let info = MessageInfo::new(TcbOp::SetSchedParams.value(), 0, 3, 2);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { sys::call(tcb.erase(), info, mcp.value(), prio.value(), 0, 0) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}

/// 设置超时故障端点。
///
/// 请求参数、权限及行为见 [`TcbOp::SetTimeoutEndpoint`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`tcb_configure`]，调用不得破坏存活的内存与线程上下文。
#[inline]
pub unsafe fn tcb_set_timeout_endpoint(tcb: Cap<Tcb>, timeout_ep: Cap<Endpoint>) -> Result<()> {
    let ptr = ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ptr);
        buffer.set_cap(0, timeout_ep);
    }
    let info = MessageInfo::new(TcbOp::SetTimeoutEndpoint.value(), 0, 1, 0);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { sys::call(tcb.erase(), info, 0, 0, 0, 0) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}

/// 读取寄存器前缀，只更新实际返回的字段，返回读取的字数。
///
/// 请求参数、权限及行为见 [`TcbOp::ReadRegisters`]。
/// 前四个结果直接取自回复寄存器，后续结果取自 IPC buffer。
///
/// # Errors
///
/// 请求超过 35 个字、内核报告错误或回复超过请求范围时返回错误。
///
/// # Safety
///
/// 同 [`tcb_configure`]；regs 不得与 IPC buffer 的物理内存重叠。
#[inline]
pub unsafe fn tcb_read_registers(
    tcb: Cap<Tcb>,
    flags: ReadRegistersFlags,
    count: u64,
    regs: &mut UserContext,
) -> Result<u64> {
    if count > UserContext::WORDS {
        return Err(Error::RegisterCount);
    }
    let ptr = ipc_buffer();
    let info = MessageInfo::new(TcbOp::ReadRegisters.value(), 0, 0, 2);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { sys::call(tcb.erase(), info, flags.value(), count, 0, 0) };
    if info.label() == 0 {
        // SAFETY: 调用返回后缓冲区仍有效，且与 regs 不重叠。
        let buffer = unsafe { &*ptr };
        read_registers_result(info.nr_mrs(), count, [mr0, mr1, mr2, mr3], buffer, regs)
    } else {
        // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
        unsafe { decode_error(ptr, info, mr0, mr1, mr2, mr3) }
    }
}

/// 写入寄存器前缀，不构造或复制完整的临时 `UserContext`。
///
/// 请求参数、权限及行为见 [`TcbOp::WriteRegisters`]。
/// flags、count 占 MR0–MR1，前两个寄存器值通过 MR2–MR3 传递，其余写入缓冲区。
/// 创建普通线程时，先初始化独占 TLS 并配置目标地址空间中的 PC、SP、TP，
/// 再以 [`UserContext::WORDS`] 写入完整上下文，使末尾的 `tpidr_el0` 一并生效。
///
/// # Errors
///
/// 请求超过 35 个字或内核报告错误时返回错误。
///
/// # Safety
///
/// 同 [`tcb_configure`]；regs 不得与 IPC buffer 重叠，目标上下文须适合恢复执行。
/// 目标线程开始使用原生 TLS 后，不得改变其 TP。
#[inline]
pub unsafe fn tcb_write_registers(
    tcb: Cap<Tcb>,
    flags: WriteRegistersFlags,
    count: u64,
    regs: &UserContext,
) -> Result<()> {
    if count > UserContext::WORDS {
        return Err(Error::RegisterCount);
    }
    let ptr = ipc_buffer();
    let len = usize::try_from(count).map_err(|_| Error::RegisterCount)?;
    // SAFETY: UserContext 的 C 布局为连续 u64，前缀不超过其完整大小。
    let words = unsafe { slice::from_raw_parts(ptr::from_ref(regs).cast::<u64>(), len) };
    if len > 2 {
        // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
        let buffer = unsafe { IpcBuffer::from_ptr(ptr) };
        buffer.msg[4..2 + len].copy_from_slice(&words[2..]);
    }
    let mr2 = words.first().copied().unwrap_or(0);
    let mr3 = words.get(1).copied().unwrap_or(0);
    // SAFETY: 调用者保证能力操作及缓冲区的安全条件，以上借用已结束。
    let (_, info, mr0, mr1, mr2, mr3) = unsafe {
        sys::call(
            tcb.erase(),
            MessageInfo::new(TcbOp::WriteRegisters.value(), 0, 0, 2 + count),
            flags.value(),
            count,
            mr2,
            mr3,
        )
    };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}

/// 在内核内按组选取并复制两个线程的寄存器。
///
/// 请求参数、权限及行为见 [`TcbOp::CopyRegisters`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`tcb_configure`]，调用不得破坏存活的内存与线程上下文。
#[inline]
pub unsafe fn tcb_copy_registers(
    tcb: Cap<Tcb>,
    source: Cap<Tcb>,
    flags: CopyRegistersFlags,
) -> Result<()> {
    let ptr = ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ptr);
        buffer.set_cap(0, source);
    }
    let info = MessageInfo::new(TcbOp::CopyRegisters.value(), 0, 1, 1);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { sys::call(tcb.erase(), info, flags.value(), 0, 0, 0) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}

/// 挂起线程并取消它当前的 IPC 等待。
///
/// 请求参数、权限及行为见 [`TcbOp::Suspend`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`tcb_configure`]，调用不得破坏存活的内存与线程上下文。
#[inline]
pub unsafe fn tcb_suspend(tcb: Cap<Tcb>) -> Result<()> {
    let ptr = ipc_buffer();
    let info = MessageInfo::new(TcbOp::Suspend.value(), 0, 0, 0);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { sys::call(tcb.erase(), info, 0, 0, 0, 0) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}

/// 取消线程的阻塞并使其进入可运行状态。
///
/// 请求参数、权限及行为见 [`TcbOp::Resume`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`tcb_configure`]，调用不得破坏存活的内存与线程上下文。
#[inline]
pub unsafe fn tcb_resume(tcb: Cap<Tcb>) -> Result<()> {
    let ptr = ipc_buffer();
    let info = MessageInfo::new(TcbOp::Resume.value(), 0, 0, 0);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { sys::call(tcb.erase(), info, 0, 0, 0, 0) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}

/// 把通知对象绑定到线程，以便唤醒它的 Endpoint 接收等待。
///
/// 请求参数、权限及行为见 [`TcbOp::BindNotification`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`tcb_configure`]，调用不得破坏存活的内存与线程上下文。
#[inline]
pub unsafe fn tcb_bind_notification(tcb: Cap<Tcb>, ntfn: Cap<Notification>) -> Result<()> {
    let ptr = ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ptr);
        buffer.set_cap(0, ntfn);
    }
    let info = MessageInfo::new(TcbOp::BindNotification.value(), 0, 1, 0);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { sys::call(tcb.erase(), info, 0, 0, 0, 0) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}

/// 解除线程的通知对象绑定。
///
/// 请求参数、权限及行为见 [`TcbOp::UnbindNotification`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`tcb_configure`]，调用不得破坏存活的内存与线程上下文。
#[inline]
pub unsafe fn tcb_unbind_notification(tcb: Cap<Tcb>) -> Result<()> {
    let ptr = ipc_buffer();
    let info = MessageInfo::new(TcbOp::UnbindNotification.value(), 0, 0, 0);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { sys::call(tcb.erase(), info, 0, 0, 0, 0) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}

/// 调用 [`TcbOp::SetFlags`]，返回更新后的标志。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`tcb_configure`]；不得在当前 Rust 代码仍使用 FP/SIMD 时禁用它们。
#[inline]
pub unsafe fn tcb_set_flags(tcb: Cap<Tcb>, clear: TcbFlags, set: TcbFlags) -> Result<TcbFlags> {
    let ptr = ipc_buffer();
    let info = MessageInfo::new(TcbOp::SetFlags.value(), 0, 0, 2);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { sys::call(tcb.erase(), info, clear.value(), set.value(), 0, 0) };
    if info.label() == 0 {
        Ok(TcbFlags::from(mr0))
    } else {
        // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
        unsafe { decode_error(ptr, info, mr0, mr1, mr2, mr3) }
    }
}

/// 设置硬件指令断点或数据观察点。
///
/// 请求参数、权限及行为见 [`TcbOp::SetBreakpoint`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`tcb_configure`]，调用不得破坏存活的内存与线程上下文。
#[inline]
pub unsafe fn tcb_set_breakpoint(
    tcb: Cap<Tcb>,
    bp: u64,
    vaddr: u64,
    kind: BreakpointType,
    size: u64,
    access: BreakpointAccess,
) -> Result<()> {
    let ptr = ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ptr);
        buffer.set_mr(4, access.value());
    }
    let info = MessageInfo::new(TcbOp::SetBreakpoint.value(), 0, 0, 5);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { sys::call(tcb.erase(), info, bp, vaddr, kind.value(), size) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}

/// 调用 [`TcbOp::GetBreakpoint`]，验证枚举字段后构造结果。
///
/// # Errors
///
/// 返回内核错误、短回复或字段编码错误。
///
/// # Safety
///
/// 同 [`tcb_configure`]。
#[inline]
pub unsafe fn tcb_get_breakpoint(tcb: Cap<Tcb>, bp: u64) -> Result<Breakpoint> {
    let ptr = ipc_buffer();
    let info = MessageInfo::new(TcbOp::GetBreakpoint.value(), 0, 0, 1);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { sys::call(tcb.erase(), info, bp, 0, 0, 0) };
    if info.label() == 0 {
        // SAFETY: 调用返回后缓冲区仍有效且独占，MR4 保存断点启用状态。
        let buffer = unsafe { &*ptr };
        breakpoint_result(info.nr_mrs(), [mr0, mr1, mr2, mr3], buffer)
    } else {
        // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
        unsafe { decode_error(ptr, info, mr0, mr1, mr2, mr3) }
    }
}

/// 停用并清除一个硬件断点。
///
/// 请求参数、权限及行为见 [`TcbOp::UnsetBreakpoint`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`tcb_configure`]，调用不得破坏存活的内存与线程上下文。
#[inline]
pub unsafe fn tcb_unset_breakpoint(tcb: Cap<Tcb>, bp: u64) -> Result<()> {
    let ptr = ipc_buffer();
    let info = MessageInfo::new(TcbOp::UnsetBreakpoint.value(), 0, 0, 1);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { sys::call(tcb.erase(), info, bp, 0, 0, 0) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}

/// 调用 [`TcbOp::ConfigureSingleStep`]，返回是否消耗断点槽。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`tcb_configure`]。
#[inline]
pub unsafe fn tcb_configure_single_step(tcb: Cap<Tcb>, bp: u64, n_insns: u64) -> Result<bool> {
    let ptr = ipc_buffer();
    let info = MessageInfo::new(TcbOp::ConfigureSingleStep.value(), 0, 0, 2);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { sys::call(tcb.erase(), info, bp, n_insns, 0, 0) };
    if info.label() == 0 {
        Ok(mr0 != 0)
    } else {
        // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
        unsafe { decode_error(ptr, info, mr0, mr1, mr2, mr3) }
    }
}

/// 只更新实际交付的寄存器前缀，未交付的字段保持原值。
#[inline]
fn read_registers_result(
    read: u64,
    requested: u64,
    head: [u64; 4],
    buffer: &IpcBuffer,
    regs: &mut UserContext,
) -> Result<u64> {
    if read > requested || read > UserContext::WORDS {
        return Err(Error::InvalidReply);
    }
    let len = usize::try_from(read).map_err(|_| Error::InvalidReply)?;
    // SAFETY: UserContext 是无填充的连续 u64，所有位模式有效；借用受 regs 约束。
    let words = unsafe {
        slice::from_raw_parts_mut(
            ptr::from_mut(regs).cast::<u64>(),
            size_of::<UserContext>() / size_of::<u64>(),
        )
    };
    let in_regs = len.min(head.len());
    words[..in_regs].copy_from_slice(&head[..in_regs]);
    if len > head.len() {
        words[4..len].copy_from_slice(&buffer.msg[4..len]);
    }
    Ok(read)
}

/// 断点结果包含两个 Rust 枚举，转换时保留其有效判别值约束。
#[inline]
fn breakpoint_result(
    count: u64,
    [vaddr, kind, size, access]: [u64; 4],
    buffer: &IpcBuffer,
) -> Result<Breakpoint> {
    if count < 5 {
        return Err(Error::InvalidReply);
    }
    Ok(Breakpoint {
        vaddr,
        kind: BreakpointType::try_from(kind).ok_or(Error::InvalidReply)?,
        size,
        access: BreakpointAccess::try_from(access).ok_or(Error::InvalidReply)?,
        enabled: buffer.msg[4] != 0,
    })
}

#[cfg(test)]
mod tests {
    use core::mem::MaybeUninit;

    use moa_uapi::{Breakpoint, BreakpointAccess, BreakpointType, IpcBuffer, UserContext};

    use super::{breakpoint_result, read_registers_result};
    use crate::cap::Error;

    #[test]
    fn read_registers_updates_only_the_delivered_prefix() {
        let mut storage = MaybeUninit::<IpcBuffer>::uninit();
        // SAFETY: 局部存储具有正确容量和对齐，且独占访问。
        let buffer = unsafe { IpcBuffer::init(storage.as_mut_ptr()) };
        for (i, word) in buffer.msg.iter_mut().enumerate() {
            *word = i as u64 + 100;
        }
        for count in [0, 1, 3, 4, 5, 17, 18, UserContext::WORDS] {
            let mut regs = UserContext::default();
            let result = read_registers_result(
                count,
                UserContext::WORDS,
                [11, 22, 33, 44],
                buffer,
                &mut regs,
            );
            assert_eq!(result, Ok(count));
            assert_eq!(regs.frame.pc, if count > 0 { 11 } else { 0 });
            assert_eq!(regs.frame.sp, if count > 1 { 22 } else { 0 });
            assert_eq!(regs.frame.spsr, if count > 2 { 33 } else { 0 });
            assert_eq!(regs.frame.x0, if count > 3 { 44 } else { 0 });
            assert_eq!(regs.frame.x1, if count > 4 { 104 } else { 0 });
            assert_eq!(regs.frame.x30, if count > 16 { 116 } else { 0 });
            assert_eq!(regs.integer.x9, if count > 17 { 117 } else { 0 });
            assert_eq!(regs.integer.tpidr_el0, if count == UserContext::WORDS { 134 } else { 0 });
        }
        assert_eq!(buffer.msg[..4], [100, 101, 102, 103]);
    }

    #[test]
    fn oversized_register_reply_does_not_modify_context() {
        let mut storage = MaybeUninit::<IpcBuffer>::uninit();
        // SAFETY: 局部存储具有正确容量和对齐，且独占访问。
        let buffer = unsafe { IpcBuffer::init(storage.as_mut_ptr()) };
        let mut regs = UserContext::default();
        regs.frame.pc = 0x4000;
        regs.integer.tpidr_el0 = 0x8000;
        let saved = regs;
        for (read, requested) in [(5, 4), (UserContext::WORDS + 1, UserContext::WORDS + 1)] {
            assert_eq!(
                read_registers_result(read, requested, [1, 2, 3, 4], buffer, &mut regs),
                Err(Error::InvalidReply)
            );
            assert_eq!(regs, saved);
        }
    }

    #[test]
    fn breakpoint_result_requires_the_fifth_word_and_valid_enums() {
        let mut storage = MaybeUninit::<IpcBuffer>::uninit();
        // SAFETY: 局部存储具有正确容量和对齐，且独占访问。
        let buffer = unsafe { IpcBuffer::init(storage.as_mut_ptr()) };
        buffer.msg[..4].fill(u64::MAX);
        buffer.msg[4] = 1;
        let head = [0x4000, BreakpointType::Data.value(), 8, BreakpointAccess::ReadWrite.value()];
        assert_eq!(breakpoint_result(4, head, buffer), Err(Error::InvalidReply));
        assert_eq!(
            breakpoint_result(5, head, buffer),
            Ok(Breakpoint {
                vaddr: 0x4000,
                kind: BreakpointType::Data,
                size: 8,
                access: BreakpointAccess::ReadWrite,
                enabled: true,
            })
        );
        assert_eq!(
            breakpoint_result(5, [0x4000, u64::MAX, 8, 0], buffer),
            Err(Error::InvalidReply)
        );
        assert_eq!(
            breakpoint_result(5, [0x4000, 0, 8, u64::MAX], buffer),
            Err(Error::InvalidReply)
        );
        buffer.msg[4] = 0;
        assert!(!breakpoint_result(5, head, buffer).unwrap().enabled);
        assert!(buffer.msg[..4].iter().all(|&word| word == u64::MAX));
    }
}
