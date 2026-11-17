//! 调度域及循环调度表的配置，直接按 UAPI 编码并调用 `sys`。
//! 所有时间参数和结果均以纳秒表示。

pub use moa_uapi::DomainSet;
use moa_uapi::{Cap, DomainSetOp, IpcBuffer, MessageInfo, Tcb, Time};

use super::error::{Result, decode_status};
use crate::ipc::ipc_buffer;
use crate::sys;

/// 将线程移入指定调度域。
///
/// 请求参数、权限及行为见 [`DomainSetOp::Set`]。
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
pub unsafe fn domain_set(ctl: Cap<DomainSet>, tcb: Cap<Tcb>, domain: u64) -> Result<()> {
    let ptr = ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ptr);
        buffer.set_cap(0, tcb);
    }
    let info = MessageInfo::new(DomainSetOp::Set.value(), 0, 1, 1);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { sys::call(ctl.erase(), info, domain, 0, 0, 0) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}

/// 修改循环调度表的一项。
///
/// 请求参数、权限及行为见 [`DomainSetOp::ScheduleConfigure`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`domain_set`]。
#[inline]
pub unsafe fn domain_schedule_configure(
    ctl: Cap<DomainSet>,
    index: u64,
    domain: u64,
    duration: Time,
) -> Result<()> {
    let ptr = ipc_buffer();
    let info = MessageInfo::new(DomainSetOp::ScheduleConfigure.value(), 0, 0, 3);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { sys::call(ctl.erase(), info, index, domain, duration.value(), 0) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}

/// 选择起始项并立即结束当前域窗口。
///
/// 请求参数、权限及行为见 [`DomainSetOp::ScheduleSetStart`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`domain_set`]。
#[inline]
pub unsafe fn domain_schedule_set_start(ctl: Cap<DomainSet>, index: u64) -> Result<()> {
    let ptr = ipc_buffer();
    let info = MessageInfo::new(DomainSetOp::ScheduleSetStart.value(), 0, 0, 1);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { sys::call(ctl.erase(), info, index, 0, 0, 0) };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}
