//! 地址空间的缓存维护，直接按 UAPI 编码并调用 `sys`。
//!
//! start、end 是虚拟地址，表示非空半开区间；范围限制见 [`VSpaceOp`]。
//! MR0–MR1 直接通过寄存器传递，成功回复没有消息字。
//! 缓存维护按缓存行执行，耗时随范围增大。

pub use moa_uapi::VSpace;
use moa_uapi::{Cap, MessageInfo, VSpaceOp};

use super::error::{Result, decode_status};
use crate::ipc::ipc_buffer;
use crate::sys;

/// 将脏数据缓存写回到一致性点，见 [`VSpaceOp::CleanData`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 调用线程的 TLS 和 IPC buffer 必须就绪，用户指针与内核绑定须指向同一块缓冲区。
/// 调用期间缓冲区须有效、可读写且独占，不得存在冲突的引用或映射别名访问。
/// 调用者须协调其他 CPU 和设备对相关缓存行的访问，维护 Rust 内存与引用不变量。
#[inline]
pub unsafe fn vspace_clean_data(vspace: Cap<VSpace>, start: u64, end: u64) -> Result<()> {
    let ptr = ipc_buffer();
    let info = MessageInfo::new(VSpaceOp::CleanData.value(), 0, 0, 2);
    // SAFETY: 调用者保证缓存操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { sys::call(vspace.erase(), info, start, end, 0, 0) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}

/// 使数据缓存失效，见 [`VSpaceOp::InvalidateData`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`vspace_clean_data`]；丢弃脏数据不得破坏存活的 Rust 值或引用。
#[inline]
pub unsafe fn vspace_invalidate_data(vspace: Cap<VSpace>, start: u64, end: u64) -> Result<()> {
    let ptr = ipc_buffer();
    let info = MessageInfo::new(VSpaceOp::InvalidateData.value(), 0, 0, 2);
    // SAFETY: 调用者保证缓存操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { sys::call(vspace.erase(), info, start, end, 0, 0) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}

/// 写回脏数据并使数据缓存失效，见 [`VSpaceOp::CleanInvalidateData`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`vspace_clean_data`]。
#[inline]
pub unsafe fn vspace_clean_invalidate_data(
    vspace: Cap<VSpace>,
    start: u64,
    end: u64,
) -> Result<()> {
    let ptr = ipc_buffer();
    let info = MessageInfo::new(VSpaceOp::CleanInvalidateData.value(), 0, 0, 2);
    // SAFETY: 调用者保证缓存操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { sys::call(vspace.erase(), info, start, end, 0, 0) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}

/// 将数据写到统一点并使对应指令缓存失效，见 [`VSpaceOp::UnifyInstruction`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`vspace_clean_data`]；调用者须同步代码修改与执行，保证取到的指令有效。
#[inline]
pub unsafe fn vspace_unify_instruction(vspace: Cap<VSpace>, start: u64, end: u64) -> Result<()> {
    let ptr = ipc_buffer();
    let info = MessageInfo::new(VSpaceOp::UnifyInstruction.value(), 0, 0, 2);
    // SAFETY: 调用者保证缓存操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { sys::call(vspace.erase(), info, start, end, 0, 0) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}
