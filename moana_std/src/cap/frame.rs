//! 物理页的映射、地址查询及缓存维护，直接按 UAPI 编码并调用 `sys`。
//!
//! MR0–MR2 直接通过寄存器传递，映射时把 `VSpace` 能力写入 IPC buffer。
//! 地址查询直接返回 MR0 中的物理地址，其余操作成功时返回 `()`。
//! 缓存维护的 start、end 是页内字节偏移，表示非空半开区间，范围限制见 [`FrameOp`]。
//! 缓存维护按缓存行执行，耗时随范围增大。

use moa_uapi::{Cap, CapRights, FrameOp, IpcBuffer, MessageInfo, VSpace};
pub use moa_uapi::{Frame, PhysAddr, VmAttributes};

use super::error::{Result, decode_error, decode_status};
use crate::ipc::ipc_buffer;
use crate::sys;

/// 建立或更新一个物理页映射，见 [`FrameOp::Map`]。
///
/// rights 限制读写权限，attr 指定内存类型和执行限制。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 调用线程的 TLS 和 IPC buffer 必须就绪，用户指针与内核绑定须指向同一块缓冲区。
/// 调用期间缓冲区须有效、可读写且独占，不得存在冲突的引用或映射别名访问。
/// 映射、权限及内存属性的变更不得破坏存活的 Rust 内存、引用和线程执行上下文。
#[inline]
pub unsafe fn page_map(
    frame: Cap<Frame>,
    vspace: Cap<VSpace>,
    vaddr: u64,
    rights: CapRights,
    attr: VmAttributes,
) -> Result<()> {
    let ptr = ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe { IpcBuffer::from_ptr(ptr) }.set_cap(0, vspace);
    let info = MessageInfo::new(FrameOp::Map.value(), 0, 1, 3);
    // SAFETY: 调用者保证映射操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { sys::call(frame.erase(), info, vaddr, rights.value(), attr.value(), 0) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}

/// 解除本能力记录的映射，见 [`FrameOp::Unmap`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`page_map`]。
/// 不得移除当前代码、栈、TLS、IPC buffer 或存活引用所依赖的映射。
#[inline]
pub unsafe fn page_unmap(frame: Cap<Frame>) -> Result<()> {
    let ptr = ipc_buffer();
    let info = MessageInfo::new(FrameOp::Unmap.value(), 0, 0, 0);
    // SAFETY: 调用者保证映射操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { sys::call(frame.erase(), info, 0, 0, 0, 0) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}

/// 读取物理页的起始地址，见 [`FrameOp::GetAddress`]。
///
/// 成功值直接取自回复 MR0，不写回 IPC buffer。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`page_map`] 的 TLS 和 IPC buffer 要求。
#[inline]
pub unsafe fn page_get_address(frame: Cap<Frame>) -> Result<PhysAddr> {
    let ptr = ipc_buffer();
    let info = MessageInfo::new(FrameOp::GetAddress.value(), 0, 0, 0);
    // SAFETY: 调用者保证缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { sys::call(frame.erase(), info, 0, 0, 0, 0) };
    if info.label() == 0 {
        Ok(PhysAddr::from(mr0))
    } else {
        // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
        unsafe { decode_error(ptr, info, mr0, mr1, mr2, mr3) }
    }
}

/// 将指定页内范围的脏数据写回到一致性点，见 [`FrameOp::CleanData`]。
///
/// start、end 为页内字节偏移。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`page_map`] 的 TLS 和 IPC buffer 要求。
/// 调用者须协调其他 CPU 和设备对相关缓存行的访问，维护 Rust 内存与引用不变量。
#[inline]
pub unsafe fn page_clean_data(frame: Cap<Frame>, start: u64, end: u64) -> Result<()> {
    let ptr = ipc_buffer();
    let info = MessageInfo::new(FrameOp::CleanData.value(), 0, 0, 2);
    // SAFETY: 调用者保证缓存操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { sys::call(frame.erase(), info, start, end, 0, 0) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}

/// 使指定页内范围的数据缓存失效，见 [`FrameOp::InvalidateData`]。
///
/// start、end 为页内字节偏移。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`page_clean_data`]；丢弃脏数据不得破坏存活的 Rust 值或引用。
#[inline]
pub unsafe fn page_invalidate_data(frame: Cap<Frame>, start: u64, end: u64) -> Result<()> {
    let ptr = ipc_buffer();
    let info = MessageInfo::new(FrameOp::InvalidateData.value(), 0, 0, 2);
    // SAFETY: 调用者保证缓存操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { sys::call(frame.erase(), info, start, end, 0, 0) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}

/// 写回并失效指定页内范围的数据缓存，见 [`FrameOp::CleanInvalidateData`]。
///
/// start、end 为页内字节偏移。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`page_clean_data`]。
#[inline]
pub unsafe fn page_clean_invalidate_data(frame: Cap<Frame>, start: u64, end: u64) -> Result<()> {
    let ptr = ipc_buffer();
    let info = MessageInfo::new(FrameOp::CleanInvalidateData.value(), 0, 0, 2);
    // SAFETY: 调用者保证缓存操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { sys::call(frame.erase(), info, start, end, 0, 0) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}

/// 将数据写到统一点并使对应指令缓存失效，见 [`FrameOp::UnifyInstruction`]。
///
/// start、end 为页内字节偏移。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`page_clean_data`]；调用者须同步代码修改与执行，保证取到的指令有效。
#[inline]
pub unsafe fn page_unify_instruction(frame: Cap<Frame>, start: u64, end: u64) -> Result<()> {
    let ptr = ipc_buffer();
    let info = MessageInfo::new(FrameOp::UnifyInstruction.value(), 0, 0, 2);
    // SAFETY: 调用者保证缓存操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { sys::call(frame.erase(), info, start, end, 0, 0) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}
