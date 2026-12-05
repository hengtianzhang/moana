//! 中断处理和核间中断发送能力的配置，直接按 UAPI 编码并调用 `sys`。

use moa_uapi::{Cap, IpcBuffer, IpiSignal, IrqHandler, MessageInfo};
pub use moa_uapi::{IpiNumber, IrqControl, IrqControlOp};

use super::error::{Error, Result, decode_status};
use crate::ipc::{call1_2, call4_2, ipc_buffer};

/// 为通过 `Retype` 创建的 handler 领取中断，保留现有触发方式。
///
/// 请求参数、权限及行为见 [`IrqControlOp::ConfigureHandler`]。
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
pub unsafe fn irq_control_configure_handler(
    ctl: Cap<IrqControl>,
    handler: Cap<IrqHandler>,
    irq: u64,
) -> Result<()> {
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe { IpcBuffer::from_ptr(ipc_buffer()).set_cap(0, handler) };
    let info = MessageInfo::with_caps(IrqControlOp::ConfigureHandler.value(), 1, 1);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1) = unsafe { call1_2(ctl.erase(), info, irq) };
    decode_status!(info, mr0, mr1)
}

/// 为通过 `Retype` 创建的 `IpiSignal` 设定编号和逻辑 CPU 掩码。
///
/// 请求参数、权限及行为见 [`IrqControlOp::ConfigureIpiSignal`]。
///
/// # Errors
///
/// 掩码切片为空时返回 `TruncatedMessage`，无法装入 IPC 消息时返回 `InvalidArgument`。
/// 内核校验目标集合，失败时返回携带详情的能力错误。
///
/// # Safety
///
/// 掩码有效时，调用者须遵守 [`irq_control_configure_handler`] 的缓冲区要求。
/// 掩码切片不得与 IPC buffer 的物理内存重叠。
#[inline]
pub unsafe fn irq_control_configure_ipi_signal(
    ctl: Cap<IrqControl>,
    signal: Cap<IpiSignal>,
    number: IpiNumber,
    cpumask: &[u64],
) -> Result<()> {
    if cpumask.is_empty() {
        return Err(Error::TruncatedMessage);
    }
    let nr_mrs = 1 + cpumask.len() as u64;
    if nr_mrs > MessageInfo::MAX_MRS {
        return Err(Error::InvalidArgument { index: 1 });
    }
    let (head, tail) = cpumask.split_at(cpumask.len().min(3));
    let mut mask = [0; 3];
    mask[..head.len()].copy_from_slice(head);
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ipc_buffer());
        buffer.set_cap(0, signal);
        buffer.msg[4..4 + tail.len()].copy_from_slice(tail);
    }
    let info = MessageInfo::with_caps(IrqControlOp::ConfigureIpiSignal.value(), 1, nr_mrs);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1) =
        unsafe { call4_2(ctl.erase(), info, number.value(), mask[0], mask[1], mask[2]) };
    decode_status!(info, mr0, mr1)
}
