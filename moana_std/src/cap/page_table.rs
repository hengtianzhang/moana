//! 非根级页表的挂接与摘除，直接按 UAPI 编码并调用 `sys`。
//!
//! MR0–MR1 直接通过寄存器传递，挂接时把 `VSpace` 能力写入 IPC buffer。
//! 成功回复没有消息字，失败时按错误码提取详情。

pub use moa_uapi::PageTable;
use moa_uapi::{Cap, IpcBuffer, MessageInfo, PageTableOp, VSpace, VmAttributes};

use super::error::{Result, decode_status};
use crate::ipc::ipc_buffer;
use crate::sys;

/// 把页表挂到指定虚拟地址路径上的首个缺失层级，见 [`PageTableOp::Map`]。
///
/// attr 在 `AArch64` 上忽略，调用者填 [`VmAttributes::empty()`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 调用线程的 TLS 和 IPC buffer 必须就绪，用户指针与内核绑定须指向同一块缓冲区。
/// 调用期间缓冲区须有效、可读写且独占，不得存在冲突的引用或映射别名访问。
/// 页表操作不得破坏存活的 Rust 内存、引用和线程执行上下文。
#[inline]
pub unsafe fn page_table_map(
    pt: Cap<PageTable>,
    vspace: Cap<VSpace>,
    vaddr: u64,
    attr: VmAttributes,
) -> Result<()> {
    let ptr = ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe { IpcBuffer::from_ptr(ptr) }.set_cap(0, vspace);
    let info = MessageInfo::new(PageTableOp::Map.value(), 0, 1, 2);
    // SAFETY: 调用者保证页表操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { sys::call(pt.erase(), info, vaddr, attr.value(), 0, 0) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}

/// 摘下页表并清空其中的页表项，见 [`PageTableOp::Unmap`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`page_table_map`]。
/// 不得移除当前代码、栈、TLS、IPC buffer 或存活引用所依赖的映射。
#[inline]
pub unsafe fn page_table_unmap(pt: Cap<PageTable>) -> Result<()> {
    let ptr = ipc_buffer();
    let info = MessageInfo::new(PageTableOp::Unmap.value(), 0, 0, 0);
    // SAFETY: 调用者保证页表操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { sys::call(pt.erase(), info, 0, 0, 0, 0) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}
