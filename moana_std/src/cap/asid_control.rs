//! ASID 池的创建，直接按 UAPI 编码并调用 `sys`。

pub use moa_uapi::AsidControl;
use moa_uapi::{AsidControlOp, Cap, IpcBuffer, MessageInfo, Untyped};

use super::cnode::CapPath;
use super::error::{Result, decode_status};
use crate::ipc::ipc_buffer;
use crate::sys;

/// 从普通 `Untyped` 创建 ASID 池，把能力写入目标空槽。
///
/// 请求参数、权限及行为见 [`AsidControlOp::MakePool`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 调用线程的 TLS 和 IPC buffer 必须就绪，用户指针与内核绑定须指向同一块缓冲区。
/// 调用期间缓冲区须有效、可读写且独占，不得存在冲突的引用或映射别名访问。
/// 能力操作不得破坏存活的 Rust 内存、引用和线程执行上下文。
#[inline]
pub unsafe fn asid_control_make_pool(
    ctl: Cap<AsidControl>,
    untyped: Cap<Untyped>,
    dest: CapPath,
) -> Result<()> {
    let ptr = ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ptr);
        buffer.set_cap(0, untyped);
        buffer.set_cap(1, dest.root);
    }
    let info = MessageInfo::new(AsidControlOp::MakePool.value(), 0, 2, 2);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { sys::call(ctl.erase(), info, dest.index, dest.depth, 0, 0) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}
