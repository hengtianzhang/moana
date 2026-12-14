//! ASID 池的配置。

pub use moa_uapi::AsidControl;
use moa_uapi::{AsidControlOp, AsidPool, Cap, IpcBuffer, MessageInfo};

use super::error::{Result, decode_status};
use crate::ipc::{call0_1, ipc_buffer};

/// 给通过 `Retype` 创建的 ASID 池分配 ASID 范围。
///
/// # Errors
///
/// 请求约束及错误条件见 [`AsidControlOp::ConfigurePool`]。
///
/// # Safety
///
/// 调用线程的 TLS 和 IPC buffer 必须就绪，用户指针与内核绑定须指向同一块缓冲区。
/// 调用期间缓冲区须有效、可读写且独占，不得存在冲突的引用或映射别名访问。
/// 能力操作不得破坏存活的 Rust 内存、引用和线程执行上下文。
#[inline]
pub unsafe fn asid_control_configure_pool(
    ctl: Cap<AsidControl>,
    pool: Cap<AsidPool>,
) -> Result<()> {
    // SAFETY: IPC buffer 由调用者独占，借用在进入系统调用前结束。
    unsafe { IpcBuffer::from_ptr(ipc_buffer()).set_cap(0, pool) };
    let info = MessageInfo::with_caps(AsidControlOp::ConfigurePool.value(), 1, 0);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0) = unsafe { call0_1(ctl.erase(), info) };
    decode_status!(info, mr0)
}
