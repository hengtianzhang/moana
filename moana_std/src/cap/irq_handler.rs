//! 中断通知的绑定、确认与解除，直接按 UAPI 编码并调用 `sys`。

pub use moa_uapi::IrqHandler;
use moa_uapi::{Cap, IpcBuffer, IrqHandlerOp, MessageInfo, Notification};

use super::error::{Result, decode_status};
use crate::ipc::ipc_buffer;
use crate::sys;

/// 设置中断到达时发送信号的 Notification。
///
/// 请求参数、权限及行为见 [`IrqHandlerOp::SetNotification`]。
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
pub unsafe fn irq_handler_set_notification(
    handler: Cap<IrqHandler>,
    ntfn: Cap<Notification>,
) -> Result<()> {
    let ptr = ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ptr);
        buffer.set_cap(0, ntfn);
    }
    let info = MessageInfo::new(IrqHandlerOp::SetNotification.value(), 0, 1, 0);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { sys::call(handler.erase(), info, 0, 0, 0, 0) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}

/// 完成中断处理，使后续中断可以再次交付。
///
/// 请求参数、权限及行为见 [`IrqHandlerOp::Ack`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`irq_handler_set_notification`]。
#[inline]
pub unsafe fn irq_handler_ack(handler: Cap<IrqHandler>) -> Result<()> {
    let ptr = ipc_buffer();
    let info = MessageInfo::new(IrqHandlerOp::Ack.value(), 0, 0, 0);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { sys::call(handler.erase(), info, 0, 0, 0, 0) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}

/// 解除通知对象绑定。
///
/// 请求参数、权限及行为见 [`IrqHandlerOp::Clear`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`irq_handler_set_notification`]。
#[inline]
pub unsafe fn irq_handler_clear(handler: Cap<IrqHandler>) -> Result<()> {
    let ptr = ipc_buffer();
    let info = MessageInfo::new(IrqHandlerOp::Clear.value(), 0, 0, 0);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { sys::call(handler.erase(), info, 0, 0, 0, 0) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}
