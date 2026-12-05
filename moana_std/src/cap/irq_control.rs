//! 中断处理能力与核间中断发送能力的领取，直接按 UAPI 编码并调用 `sys`。

use moa_uapi::{Cap, IpcBuffer, MessageInfo, Untyped};
pub use moa_uapi::{IpiNumber, IrqControl, IrqControlOp};

use super::cnode::CapPath;
use super::error::{Error, Result, decode_status};
use crate::ipc::{call3_4, call4_4, ipc_buffer};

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
pub unsafe fn irq_control_get(
    ctl: Cap<IrqControl>,
    untyped: Cap<Untyped>,
    irq: u64,
    dest: &CapPath,
) -> Result<()> {
    let ptr = ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ptr);
        buffer.set_cap(0, untyped);
        buffer.set_cap(1, dest.root);
    }
    let info = MessageInfo::with_caps(IrqControlOp::Get.value(), 2, 3);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { call3_4(ctl.erase(), info, irq, dest.index, dest.depth) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status!(info, mr0, mr1, mr2, mr3) }
}

/// 从普通 `Untyped` 创建绑定编号和逻辑 CPU 掩码的核间中断发送能力。
///
/// 请求参数、权限及行为见 [`IrqControlOp::IssueIpiSignal`]。
/// 根据启动核数调用 [`IrqControlOp::ipi_signal_size`]，取得所需的 Untyped 字节数。
///
/// # Errors
///
/// 掩码切片为空时返回 `TruncatedMessage`，无法装入 IPC 消息时返回 `InvalidArgument`。
/// 内核校验目标集合，失败时返回携带详情的能力错误。
///
/// # Safety
///
/// 掩码能装入 IPC 消息且至少有一个字时，调用者须遵守 [`irq_control_get`] 的要求。
/// 掩码切片不得与 IPC buffer 的物理内存重叠。
#[inline]
pub unsafe fn irq_control_issue_ipi_signal(
    ctl: Cap<IrqControl>,
    untyped: Cap<Untyped>,
    number: IpiNumber,
    cpumask: &[u64],
    dest: &CapPath,
) -> Result<()> {
    let Some((&first, tail)) = cpumask.split_first() else {
        return Err(Error::TruncatedMessage);
    };
    let nr_mrs = 3 + cpumask.len() as u64;
    if nr_mrs > MessageInfo::MAX_MRS {
        return Err(Error::InvalidArgument { index: 3 });
    }
    let ptr = ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ptr);
        buffer.set_cap(0, untyped);
        buffer.set_cap(1, dest.root);
        buffer.msg[4..4 + tail.len()].copy_from_slice(tail);
    }
    let info = MessageInfo::with_caps(IrqControlOp::IssueIpiSignal.value(), 2, nr_mrs);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { call4_4(ctl.erase(), info, number.value(), dest.index, dest.depth, first) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status!(info, mr0, mr1, mr2, mr3) }
}
