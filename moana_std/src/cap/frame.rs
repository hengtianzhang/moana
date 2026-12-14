//! 物理页的映射、地址查询及缓存维护。
//!
//! 缓存维护的 `start`、`end` 是页内字节偏移，表示非空半开区间。
//! 操作按缓存行执行，端点所在缓存行中的相邻字节也可能受影响。

use moa_uapi::{Cap, CapRights, FrameOp, IpcBuffer, MessageInfo, VSpace};
pub use moa_uapi::{Frame, PhysAddr, VmAttributes};

use super::error::{Result, decode_status};
use crate::ipc::{self, call0_0, call0_1, call2_4, call3_4};

/// 建立或更新一个物理页映射。
///
/// rights 限制读写权限，attr 指定内存类型和执行限制。
///
/// # Errors
///
/// 请求约束及错误条件见 [`FrameOp::Map`]。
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
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe { IpcBuffer::from_ptr(ipc::ipc_buffer()).set_cap(0, vspace) };
    let info = MessageInfo::with_caps(FrameOp::Map.value(), 1, 3);
    // SAFETY: 调用者保证映射操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { call3_4(frame.erase(), info, vaddr, rights.value(), attr.value()) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status!(info, mr0, mr1, mr2, mr3) }
}

/// 解除本能力记录的映射。
///
/// # Errors
///
/// 请求约束及错误条件见 [`FrameOp::Unmap`]。
///
/// # Safety
///
/// `frame` 须指向有效的 `Frame` 能力。
/// 不得移除当前代码、栈、TLS、IPC buffer 或存活引用所依赖的映射。
#[inline]
pub unsafe fn page_unmap(frame: Cap<Frame>) -> Result<()> {
    let info = MessageInfo::new(FrameOp::Unmap.value(), 0);
    // SAFETY: 调用者保证目标能力及操作符合 UAPI。
    let (_, info) = unsafe { call0_0(frame.erase(), info) };
    decode_status!(info)
}

/// 读取物理页的起始地址。
///
/// 成功值直接取自回复 MR0，不写回 IPC buffer。
///
/// # Errors
///
/// 请求约束及错误条件见 [`FrameOp::GetAddress`]。
///
/// # Safety
///
/// `frame` 须指向有效的 `Frame` 能力。
#[inline]
pub unsafe fn page_get_address(frame: Cap<Frame>) -> Result<PhysAddr> {
    let info = MessageInfo::new(FrameOp::GetAddress.value(), 0);
    // SAFETY: 调用者保证目标能力及操作符合 UAPI。
    let (_, info, mr0) = unsafe { call0_1(frame.erase(), info) };
    decode_status!(info => Ok(PhysAddr::from(mr0)))
}

/// 将指定页内范围的脏数据写回到一致性点。
///
/// start、end 为页内字节偏移。
///
/// # Errors
///
/// 请求约束及错误条件见 [`FrameOp::CleanData`]。
///
/// # Safety
///
/// 同 [`page_map`] 的 TLS 和 IPC buffer 要求。
/// 调用者须协调其他 CPU 和设备对相关缓存行的访问，维护 Rust 内存与引用不变量。
#[inline]
pub unsafe fn page_clean_data(frame: Cap<Frame>, start: u64, end: u64) -> Result<()> {
    let info = MessageInfo::new(FrameOp::CleanData.value(), 2);
    // SAFETY: 调用者保证缓存操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { call2_4(frame.erase(), info, start, end) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status!(info, mr0, mr1, mr2, mr3) }
}

/// 使指定页内范围的数据缓存失效。
///
/// start、end 为页内字节偏移。
///
/// # Errors
///
/// 请求约束及错误条件见 [`FrameOp::InvalidateData`]。
///
/// # Safety
///
/// 同 [`page_clean_data`]；丢弃脏数据不得破坏存活的 Rust 值或引用。
#[inline]
pub unsafe fn page_invalidate_data(frame: Cap<Frame>, start: u64, end: u64) -> Result<()> {
    let info = MessageInfo::new(FrameOp::InvalidateData.value(), 2);
    // SAFETY: 调用者保证缓存操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { call2_4(frame.erase(), info, start, end) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status!(info, mr0, mr1, mr2, mr3) }
}

/// 写回并失效指定页内范围的数据缓存。
///
/// start、end 为页内字节偏移。
///
/// # Errors
///
/// 请求约束及错误条件见 [`FrameOp::CleanInvalidateData`]。
///
/// # Safety
///
/// 同 [`page_clean_data`]。
#[inline]
pub unsafe fn page_clean_invalidate_data(frame: Cap<Frame>, start: u64, end: u64) -> Result<()> {
    let info = MessageInfo::new(FrameOp::CleanInvalidateData.value(), 2);
    // SAFETY: 调用者保证缓存操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { call2_4(frame.erase(), info, start, end) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status!(info, mr0, mr1, mr2, mr3) }
}

/// 将数据写到统一点并使对应指令缓存失效。
///
/// start、end 为页内字节偏移。
///
/// # Errors
///
/// 请求约束及错误条件见 [`FrameOp::UnifyInstruction`]。
///
/// # Safety
///
/// 同 [`page_clean_data`]；调用者须同步代码修改与执行，保证取到的指令有效。
#[inline]
pub unsafe fn page_unify_instruction(frame: Cap<Frame>, start: u64, end: u64) -> Result<()> {
    let info = MessageInfo::new(FrameOp::UnifyInstruction.value(), 2);
    // SAFETY: 调用者保证缓存操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { call2_4(frame.erase(), info, start, end) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status!(info, mr0, mr1, mr2, mr3) }
}
