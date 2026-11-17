//! 地址空间标识符的分配，直接按 UAPI 编码并调用 `sys`。

pub use moa_uapi::AsidPool;
use moa_uapi::{AsidPoolOp, Cap, IpcBuffer, MessageInfo, VSpace};

use super::error::{Result, decode_status};
use crate::ipc::ipc_buffer;
use crate::sys;

/// 给尚未登记的 `VSpace` 分配一个非零 ASID。
///
/// 请求参数、权限及行为见 [`AsidPoolOp::Assign`]。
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
pub unsafe fn asid_pool_assign(pool: Cap<AsidPool>, vspace: Cap<VSpace>) -> Result<()> {
    let ptr = ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ptr);
        buffer.set_cap(0, vspace);
    }
    let info = MessageInfo::new(AsidPoolOp::Assign.value(), 0, 1, 0);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { sys::call(pool.erase(), info, 0, 0, 0, 0) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}
