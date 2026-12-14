//! 从无类型内存派生内核对象。

use moa_uapi::{Cap, IpcBuffer, MessageInfo};
pub use moa_uapi::{ObjectType, Untyped, UntypedOp};

use super::cnode::CapPath;
use super::error::{Error, Result, decode_status};
use crate::ipc::{self, call4_4};

/// 从 `Untyped` 创建对象，并把新能力放入目标 `CNode` 的连续空槽。
///
/// `dest` 定位接收能力的 `CNode`，`offset` 和 `count` 指定连续槽的起点与数量。
/// 成功返回本批对象末尾相对源 Untyped 物理起点的字节偏移，包含对齐填充。
///
/// # Errors
///
/// 参数、空槽或内存不满足 [`UntypedOp::Retype`] 的要求时返回能力错误。
/// 成功回复没有恰好一个消息字时返回 [`Error::InvalidReply`]。
///
/// # Safety
///
/// 调用线程的 TLS 和 IPC buffer 必须就绪，用户指针与内核绑定须指向同一块缓冲区。
/// 调用期间缓冲区须有效、可读写且独占，不得存在冲突的引用或映射别名访问。
/// 对象创建和内存重用不得破坏存活的 Rust 内存、引用和线程执行上下文。
#[inline]
pub unsafe fn untyped_retype(
    untyped: Cap<Untyped>,
    ty: ObjectType,
    object_arg: u64,
    dest: &CapPath,
    offset: u64,
    count: u64,
    alignment: u64,
) -> Result<u64> {
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ipc::ipc_buffer());
        buffer.set_mr(4, offset);
        buffer.set_mr(5, count);
        buffer.set_mr(6, alignment);
        buffer.set_cap(0, dest.root);
    }
    let info = MessageInfo::with_caps(UntypedOp::Retype.value(), 1, 7);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { call4_4(untyped.erase(), info, ty.value(), object_arg, dest.index, dest.depth) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe {
        decode_status!(info, mr0, mr1, mr2, mr3 => {
            if info.nr_mrs() == 1 {
                Ok(mr0)
            } else {
                Err(Error::InvalidReply)
            }
        })
    }
}
