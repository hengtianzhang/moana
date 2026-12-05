//! TCB 线程配置、调度及寄存器操作，直接按 UAPI 编码并调用 `sys`。
//!
//! MR0–MR3 直接通过寄存器传递，其余参数及附带能力通过 IPC buffer 传递。
//! 成功结果按各操作的布局提取。

use moa_uapi::{
    CNode, Cap, CapData, Endpoint, Frame, IpcBuffer, MessageInfo, Notification, TcbOp, VSpace,
};
pub use moa_uapi::{
    CopyRegistersFlags, Priority, ReadRegistersFlags, Tcb, UserContext, WriteRegistersFlags,
};

use super::error::{Error, Result, decode_status};
use crate::ipc::{self, call0_0, call0_1, call1_1, call1_2, call3_1, call3_4, call4_1};

/// 挂起线程的运行环境和入口参数。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TcbConfig {
    /// 作为能力空间根的 `CNode`。
    pub cnode: Cap<CNode>,
    /// 根能力的 guard 数据。零表示使用源能力的 guard。
    pub cnode_data: CapData,
    /// 已分配 ASID 的 `VSpace` 根。
    pub vspace: Cap<VSpace>,
    /// 目标线程的 IPC buffer 虚拟地址。零表示停用。
    pub ipc_buffer: u64,
    /// IPC buffer 的后备内存。
    pub buffer_frame: Cap<Frame>,
    /// 初始栈指针。
    pub sp: u64,
    /// 入口指令地址。
    pub pc: u64,
    /// 通过 x0 传入的入口参数。
    pub arg0: u64,
}

/// 一次设置挂起线程的运行环境和入口寄存器。
///
/// 请求参数、权限及行为见 [`TcbOp::Configure`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`tcb_set_cnode`] 的目标能力和缓冲区要求。
/// 目标地址空间须支持入口的代码、栈及 IPC buffer 映射。
/// 调用者须初始化已启用的 IPC buffer，并在使用前设置目标线程的用户态指针。
#[inline]
pub unsafe fn tcb_configure(tcb: Cap<Tcb>, config: &TcbConfig) -> Result<()> {
    // SAFETY: 调用者独占有效的缓冲区，系统调用前结束借用。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ipc::ipc_buffer());
        buffer.set_cap(0, config.cnode);
        buffer.set_cap(1, config.vspace);
        buffer.set_cap(2, config.buffer_frame);
        buffer.set_mr(4, config.arg0);
    }
    let info = MessageInfo::with_caps(TcbOp::Configure.value(), 3, 5);
    // SAFETY: 调用者保证能力操作和内存有效，寄存器参数占 MR0–MR3。
    let (_, info, mr0) = unsafe {
        call4_1(
            tcb.erase(),
            info,
            config.cnode_data.value(),
            config.ipc_buffer,
            config.sp,
            config.pc,
        )
    };
    decode_status!(info, mr0)
}

/// 设置作为目标线程能力空间根的 `CNode`。
///
/// 请求参数、权限及行为见 [`TcbOp::SetCNode`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 调用期间，若 `tcb` 解析到非空槽，该槽须持有 `Tcb` 能力。
/// 调用线程的 TLS 和 IPC buffer 必须就绪，用户指针与内核绑定须指向同一块缓冲区。
/// 调用期间缓冲区须有效、可读写且独占，不得存在冲突的引用或映射别名访问。
/// 配置不得破坏存活的 Rust 内存、引用和线程上下文；返回后上述缓冲区仍须有效。
#[inline]
pub unsafe fn tcb_set_cnode(tcb: Cap<Tcb>, cnode: Cap<CNode>, cnode_data: CapData) -> Result<()> {
    let ptr = ipc::ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ptr);
        buffer.set_cap(0, cnode);
    }
    let info = MessageInfo::with_caps(TcbOp::SetCNode.value(), 1, 1);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0) = unsafe { call1_1(tcb.erase(), info, cnode_data.value()) };
    decode_status!(info, mr0)
}

/// 设置目标线程的 `VSpace` 根能力。
///
/// 请求参数、权限及行为见 [`TcbOp::SetVSpace`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`tcb_set_cnode`] 的目标能力和缓冲区要求。
/// 新地址空间须支持目标线程下一次执行所需的映射及已有 IPC buffer 的绑定。
#[inline]
pub unsafe fn tcb_set_vspace(tcb: Cap<Tcb>, vspace: Cap<VSpace>) -> Result<()> {
    // SAFETY: 调用者满足地址空间切换及缓冲区要求。
    unsafe { set_tcb_cap(tcb, vspace, TcbOp::SetVSpace) }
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
/// 同 [`tcb_set_cnode`] 的目标能力和缓冲区要求。
/// 设置当前线程时，返回后的内核绑定须与用户缓冲区指针对应。
#[inline]
pub unsafe fn tcb_set_ipc_buffer(
    tcb: Cap<Tcb>,
    ipc_buffer: u64,
    buffer_frame: Cap<Frame>,
) -> Result<()> {
    let ptr = ipc::ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ptr);
        buffer.set_cap(0, buffer_frame);
    }
    let info = MessageInfo::with_caps(TcbOp::SetIpcBuffer.value(), 1, 1);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0) = unsafe { call1_1(tcb.erase(), info, ipc_buffer) };
    decode_status!(info, mr0)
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
/// 同 [`tcb_set_cnode`] 的目标能力和缓冲区要求。
#[inline]
pub unsafe fn tcb_set_priority(tcb: Cap<Tcb>, authority: Cap<Tcb>, prio: Priority) -> Result<()> {
    let ptr = ipc::ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ptr);
        buffer.set_cap(0, authority);
    }
    let info = MessageInfo::with_caps(TcbOp::SetPriority.value(), 1, 1);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1) = unsafe { call1_2(tcb.erase(), info, prio.value()) };
    decode_status!(info, mr0, mr1)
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
/// 同 [`tcb_set_cnode`] 的目标能力和缓冲区要求。
#[inline]
pub unsafe fn tcb_set_mc_priority(tcb: Cap<Tcb>, authority: Cap<Tcb>, mcp: Priority) -> Result<()> {
    let ptr = ipc::ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ptr);
        buffer.set_cap(0, authority);
    }
    let info = MessageInfo::with_caps(TcbOp::SetMcPriority.value(), 1, 1);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1) = unsafe { call1_2(tcb.erase(), info, mcp.value()) };
    decode_status!(info, mr0, mr1)
}

/// 设置普通故障端点。
///
/// 请求参数、权限及行为见 [`TcbOp::SetFaultEndpoint`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`tcb_set_cnode`] 的目标能力和缓冲区要求。
#[inline]
pub unsafe fn tcb_set_fault_endpoint(tcb: Cap<Tcb>, fault_ep: Cap<Endpoint>) -> Result<()> {
    // SAFETY: 调用者满足故障端点配置的能力和缓冲区要求。
    unsafe { set_tcb_cap(tcb, fault_ep, TcbOp::SetFaultEndpoint) }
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
/// 同 [`tcb_set_cnode`] 的目标能力和缓冲区要求。
#[inline]
pub unsafe fn tcb_set_timeout_endpoint(tcb: Cap<Tcb>, timeout_ep: Cap<Endpoint>) -> Result<()> {
    // SAFETY: 调用者满足故障端点配置的能力和缓冲区要求。
    unsafe { set_tcb_cap(tcb, timeout_ep, TcbOp::SetTimeoutEndpoint) }
}

/// 设置调试故障端点，见 [`TcbOp::SetDebugEndpoint`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`tcb_set_timeout_endpoint`]。
#[inline]
pub unsafe fn tcb_set_debug_endpoint(tcb: Cap<Tcb>, debug_ep: Cap<Endpoint>) -> Result<()> {
    // SAFETY: 调用者满足故障端点配置的能力和缓冲区要求。
    unsafe { set_tcb_cap(tcb, debug_ep, TcbOp::SetDebugEndpoint) }
}

#[inline]
unsafe fn set_tcb_cap<T>(tcb: Cap<Tcb>, cap: Cap<T>, op: TcbOp) -> Result<()> {
    let ptr = ipc::ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ptr);
        buffer.set_cap(0, cap);
    }
    let info = MessageInfo::with_caps(op.value(), 1, 0);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0) = unsafe { call0_1(tcb.erase(), info) };
    decode_status!(info, mr0)
}

/// 读取指定范围，返回实际字数，结果依次写入 IPC buffer 的 MR0 起。
///
/// 请求参数、权限及行为见 [`TcbOp::ReadRegisters`]。
///
/// # Errors
///
/// 内核报告错误或回复超过请求数量时返回错误。
///
/// # Safety
///
/// `tcb` 须指向有效的 `Tcb` 能力，当前线程须独占已初始化的 IPC buffer。
/// 接收超过四个字时，缓冲区还须具备内核写权限。
#[inline]
pub unsafe fn tcb_read_registers(
    tcb: Cap<Tcb>,
    flags: ReadRegistersFlags,
    start: u64,
    count: u64,
) -> Result<u64> {
    let info = MessageInfo::new(TcbOp::ReadRegisters.value(), 3);
    // SAFETY: 调用者保证目标能力和 IPC buffer 有效。
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { call3_4(tcb.erase(), info, flags.value(), start, count) };
    decode_status!(info, mr0, mr1 => {
        let read = info.nr_mrs();
        if read > count || read > UserContext::WORDS {
            return Err(Error::InvalidReply);
        }
        let head = read.min(4) as usize;
        // SAFETY: 系统调用已完成，缓冲区由当前线程独占。
        let buffer = unsafe { IpcBuffer::from_ptr(ipc::ipc_buffer()) };
        buffer.msg[..head].copy_from_slice(&[mr0, mr1, mr2, mr3][..head]);
        Ok(read)
    })
}

/// 将 IPC buffer 从 MR3 起的 `count` 个字写入目标寄存器。
///
/// 请求参数、权限及行为见 [`TcbOp::WriteRegisters`]。
///
/// # Errors
///
/// 数量超过 [`UserContext::WORDS`] 或内核拒绝请求时返回错误。
///
/// # Safety
///
/// `tcb` 须指向有效的 `Tcb` 能力，写入后的现场须适合恢复执行。
/// 目标线程使用原生 TLS 后，调用者须保持其 TP 有效。
/// 非空请求须独占已初始化的 IPC buffer，超过一个数据字时还须具备内核读权限。
#[inline]
pub unsafe fn tcb_write_registers(
    tcb: Cap<Tcb>,
    flags: WriteRegistersFlags,
    start: u64,
    count: u64,
) -> Result<()> {
    if count > UserContext::WORDS {
        return Err(Error::InvalidArgument { index: 2 });
    }
    let info = MessageInfo::new(TcbOp::WriteRegisters.value(), 3 + count);
    // SAFETY: 调用者保证目标能力和输入有效，缓冲区的借用在系统调用前结束。
    let (_, info, mr0) = unsafe {
        if count == 0 {
            call3_1(tcb.erase(), info, flags.value(), start, count)
        } else {
            let first = IpcBuffer::from_ptr(ipc::ipc_buffer()).mr(3);
            call4_1(tcb.erase(), info, flags.value(), start, count, first)
        }
    };
    decode_status!(info, mr0)
}

/// 在内核内复制两个线程从 `start` 起的 `count` 个寄存器字。
///
/// 请求参数、权限及行为见 [`TcbOp::CopyRegisters`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`tcb_set_cnode`] 的目标能力和缓冲区要求。
#[inline]
pub unsafe fn tcb_copy_registers(
    tcb: Cap<Tcb>,
    source: Cap<Tcb>,
    flags: CopyRegistersFlags,
    start: u64,
    count: u64,
) -> Result<()> {
    let ptr = ipc::ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ptr);
        buffer.set_cap(0, source);
    }
    let info = MessageInfo::with_caps(TcbOp::CopyRegisters.value(), 1, 3);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0) = unsafe { call3_1(tcb.erase(), info, flags.value(), start, count) };
    decode_status!(info, mr0)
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
/// `tcb` 须指向有效的 `Tcb` 能力，挂起操作不得破坏存活的内存与线程上下文。
#[inline]
pub unsafe fn tcb_suspend(tcb: Cap<Tcb>) -> Result<()> {
    let info = MessageInfo::new(TcbOp::Suspend.value(), 0);
    // SAFETY: 调用者保证目标能力及操作符合 UAPI。
    let (_, info) = unsafe { call0_0(tcb.erase(), info) };
    decode_status!(info)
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
/// `tcb` 须指向有效的 `Tcb` 能力，被恢复线程的上下文须适合继续执行。
#[inline]
pub unsafe fn tcb_resume(tcb: Cap<Tcb>) -> Result<()> {
    let info = MessageInfo::new(TcbOp::Resume.value(), 0);
    // SAFETY: 调用者保证目标能力及操作符合 UAPI。
    let (_, info) = unsafe { call0_0(tcb.erase(), info) };
    decode_status!(info)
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
/// 同 [`tcb_set_cnode`] 的目标能力和缓冲区要求。
#[inline]
pub unsafe fn tcb_bind_notification(tcb: Cap<Tcb>, ntfn: Cap<Notification>) -> Result<()> {
    let ptr = ipc::ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ptr);
        buffer.set_cap(0, ntfn);
    }
    let info = MessageInfo::with_caps(TcbOp::BindNotification.value(), 1, 0);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0) = unsafe { call0_1(tcb.erase(), info) };
    decode_status!(info, mr0)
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
/// `tcb` 须指向有效的 `Tcb` 能力，调用者须维护线程与通知对象的同步。
#[inline]
pub unsafe fn tcb_unbind_notification(tcb: Cap<Tcb>) -> Result<()> {
    let info = MessageInfo::new(TcbOp::UnbindNotification.value(), 0);
    // SAFETY: 调用者保证目标能力及操作符合 UAPI。
    let (_, info) = unsafe { call0_0(tcb.erase(), info) };
    decode_status!(info)
}
