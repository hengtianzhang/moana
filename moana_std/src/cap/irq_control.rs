//! 中断处理能力与 SGI 发送能力的领取，直接按 UAPI 编码并调用 `sys`。

use moa_uapi::{Cap, IpcBuffer, IrqControlOp, MessageInfo};
pub use moa_uapi::{IrqControl, IrqTrigger};

use super::cnode::CapPath;
use super::error::{Result, decode_status};
use crate::ipc::ipc_buffer;
use crate::sys;

/// 领取一个中断的处理能力，保留现有触发方式。
///
/// 请求参数、权限及行为见 [`IrqControlOp::Get`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 调用线程的 TLS 和 IPC buffer 必须就绪，用户指针与内核绑定须指向同一块缓冲区。
/// 调用期间缓冲区须有效、可读写且独占，不得存在冲突的引用或映射别名访问。
/// 调用者还须维护设备协议和中断处理所需的同步。
/// 能力操作不得破坏存活的 Rust 内存、引用和线程执行上下文。
#[inline]
pub unsafe fn irq_control_get(ctl: Cap<IrqControl>, irq: u64, dest: CapPath) -> Result<()> {
    let ptr = ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ptr);
        buffer.set_cap(0, dest.root);
    }
    let info = MessageInfo::new(IrqControlOp::Get.value(), 0, 1, 3);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { sys::call(ctl.erase(), info, irq, dest.index, dest.depth, 0) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}

/// 领取中断处理能力，并配置电平或边沿触发。
///
/// 请求参数、权限及行为见 [`IrqControlOp::GetTrigger`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`irq_control_get`]。
#[inline]
pub unsafe fn irq_control_get_trigger(
    ctl: Cap<IrqControl>,
    irq: u64,
    trigger: IrqTrigger,
    dest: CapPath,
) -> Result<()> {
    let ptr = ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ptr);
        buffer.set_cap(0, dest.root);
    }
    let info = MessageInfo::new(IrqControlOp::GetTrigger.value(), 0, 1, 4);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { sys::call(ctl.erase(), info, irq, trigger.value(), dest.index, dest.depth) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}

/// 创建固定目标与 SGI 编号的发送能力。
///
/// 请求参数、权限及行为见 [`IrqControlOp::IssueSgiSignal`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`irq_control_get`]。
#[inline]
pub unsafe fn irq_control_issue_sgi_signal(
    ctl: Cap<IrqControl>,
    sgi: u64,
    target: u64,
    dest: CapPath,
) -> Result<()> {
    let ptr = ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ptr);
        buffer.set_cap(0, dest.root);
    }
    let info = MessageInfo::new(IrqControlOp::IssueSgiSignal.value(), 0, 1, 4);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { sys::call(ctl.erase(), info, sgi, target, dest.index, dest.depth) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}
