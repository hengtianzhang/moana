//! `CNode` 槽位操作，直接按 UAPI 编码并调用 `sys`。
//!
//! MR0–MR3 直接通过寄存器传递，其余参数及附带能力写入当前线程的 IPC buffer。
//! 成功回复没有消息字；失败时按错误码提取详情，直接放入返回值。

pub use moa_uapi::{CNode, CapData, CapRights};
use moa_uapi::{CNodeOp, Cap, IpcBuffer, MessageInfo};

use super::error::{Result, decode_status};
use crate::ipc::ipc_buffer;
use crate::sys;

/// 相对一个 `CNode` 根能力寻址的槽或子节点。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CapPath {
    /// 查找根能力。
    pub root: Cap<CNode>,
    /// 槽位索引。
    pub index: u64,
    /// 解析索引的位数。
    pub depth: u64,
}

/// 派生一份能力到目标空槽，并按掩码限制权限，见 [`CNodeOp::Copy`]。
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
pub unsafe fn cnode_copy(dest: CapPath, src: CapPath, rights: CapRights) -> Result<()> {
    let ptr = ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ptr);
        buffer.set_mr(4, rights.value());
        buffer.set_cap(0, src.root);
    }
    let info = MessageInfo::new(CNodeOp::Copy.value(), 0, 1, 5);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { sys::call(dest.root.erase(), info, dest.index, dest.depth, src.index, src.depth) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}

/// 派生并减权，同时设置新能力的附加数据，见 [`CNodeOp::Mint`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`cnode_copy`]。
#[inline]
pub unsafe fn cnode_mint(
    dest: CapPath,
    src: CapPath,
    rights: CapRights,
    data: CapData,
) -> Result<()> {
    let ptr = ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ptr);
        buffer.set_mr(4, rights.value());
        buffer.set_mr(5, data.value());
        buffer.set_cap(0, src.root);
    }
    let info = MessageInfo::new(CNodeOp::Mint.value(), 0, 1, 6);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { sys::call(dest.root.erase(), info, dest.index, dest.depth, src.index, src.depth) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}

/// 把源能力移入目标空槽，见 [`CNodeOp::Move`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`cnode_copy`]。
#[inline]
pub unsafe fn cnode_move(dest: CapPath, src: CapPath) -> Result<()> {
    let ptr = ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe { IpcBuffer::from_ptr(ptr) }.set_cap(0, src.root);
    let info = MessageInfo::new(CNodeOp::Move.value(), 0, 1, 4);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { sys::call(dest.root.erase(), info, dest.index, dest.depth, src.index, src.depth) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}

/// 移动能力，同时更新附加数据，见 [`CNodeOp::Mutate`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`cnode_copy`]。
#[inline]
pub unsafe fn cnode_mutate(dest: CapPath, src: CapPath, data: CapData) -> Result<()> {
    let ptr = ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ptr);
        buffer.set_mr(4, data.value());
        buffer.set_cap(0, src.root);
    }
    let info = MessageInfo::new(CNodeOp::Mutate.value(), 0, 1, 5);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { sys::call(dest.root.erase(), info, dest.index, dest.depth, src.index, src.depth) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}

/// 将中间槽移到目标槽，再将源槽移到中间槽，见 [`CNodeOp::Rotate`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`cnode_copy`]。
#[inline]
pub unsafe fn cnode_rotate(
    dest: CapPath,
    pivot: CapPath,
    pivot_data: CapData,
    src: CapPath,
    src_data: CapData,
) -> Result<()> {
    let ptr = ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ptr);
        buffer.set_mr(4, pivot.depth);
        buffer.set_mr(5, src_data.value());
        buffer.set_mr(6, src.index);
        buffer.set_mr(7, src.depth);
        buffer.set_cap(0, pivot.root);
        buffer.set_cap(1, src.root);
    }
    let info = MessageInfo::new(CNodeOp::Rotate.value(), 0, 2, 8);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) = unsafe {
        sys::call(dest.root.erase(), info, dest.index, dest.depth, pivot_data.value(), pivot.index)
    };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}

/// 删除一个能力并清空其槽，见 [`CNodeOp::Delete`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`cnode_copy`]。
#[inline]
pub unsafe fn cnode_delete(slot: CapPath) -> Result<()> {
    let ptr = ipc_buffer();
    let info = MessageInfo::new(CNodeOp::Delete.value(), 0, 0, 2);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { sys::call(slot.root.erase(), info, slot.index, slot.depth, 0, 0) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}

/// 删除目标能力的可撤销派生后代，见 [`CNodeOp::Revoke`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`cnode_copy`]。
#[inline]
pub unsafe fn cnode_revoke(slot: CapPath) -> Result<()> {
    let ptr = ipc_buffer();
    let info = MessageInfo::new(CNodeOp::Revoke.value(), 0, 0, 2);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { sys::call(slot.root.erase(), info, slot.index, slot.depth, 0, 0) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}

/// 取消指定 Endpoint 与 badge 上尚未交付的发送，见 [`CNodeOp::CancelBadgedSends`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`cnode_copy`]。
#[inline]
pub unsafe fn cnode_cancel_badged_sends(slot: CapPath) -> Result<()> {
    let ptr = ipc_buffer();
    let info = MessageInfo::new(CNodeOp::CancelBadgedSends.value(), 0, 0, 2);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { sys::call(slot.root.erase(), info, slot.index, slot.depth, 0, 0) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}
