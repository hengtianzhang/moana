//! 从无类型内存派生内核对象，直接按 UAPI 编码并调用 `sys`。

use moa_uapi::{Cap, IpcBuffer, MessageInfo, UntypedOp};
pub use moa_uapi::{ObjectType, Untyped};

use super::cnode::CapPath;
use super::error::{Error, Result, decode_status};
use crate::ipc::{call4_4, ipc_buffer};

/// 从 `Untyped` 创建对象，并把新能力放入目标 `CNode` 的连续空槽。
///
/// 对象特定参数 `object_arg` 的含义及请求行为见 [`UntypedOp::Retype`]。
/// dest 定位接收能力的 `CNode`；深度为零时直接使用根能力，忽略索引。
/// offset 是该节点内的起始槽下标，count 是创建数量。
/// 成功返回相对源 Untyped 物理起点的新游标，单位为字节，包含对齐填充。
/// MR0–MR3 直接通过寄存器传递，其余参数和目标根能力写入 IPC buffer。
///
/// # Errors
///
/// 返回携带详情的能力错误。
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
    let ptr = ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ptr);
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
