//! 调度域及循环调度表的配置，直接按 UAPI 编码并调用 `sys`。
//! 所有时间参数和结果均以纳秒表示。

use moa_time::TimeNs;
pub use moa_uapi::DomainControl;
use moa_uapi::{Cap, DomainControlOp, IpcBuffer, MessageInfo, Tcb};

use super::error::{Result, decode_status};
use crate::ipc::{call1_1, call1_2, call3_2, ipc_buffer};

/// 将线程移入指定调度域。
///
/// 请求参数、权限及行为见 [`DomainControlOp::Set`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 调用期间，若 `ctl` 解析到非空槽，该槽须持有 `DomainControl` 能力。
/// 调用线程的 TLS 和 IPC buffer 必须就绪，用户指针与内核绑定须指向同一块缓冲区。
/// 调用期间缓冲区须有效、可读写且独占，不得存在冲突的引用或映射别名访问。
/// 能力操作不得破坏存活的 Rust 内存、引用和线程执行上下文。
#[inline]
pub unsafe fn domain_set(ctl: Cap<DomainControl>, tcb: Cap<Tcb>, domain: u64) -> Result<()> {
    let ptr = ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ptr);
        buffer.set_cap(0, tcb);
    }
    let info = MessageInfo::with_caps(DomainControlOp::Set.value(), 1, 1);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0) = unsafe { call1_1(ctl.erase(), info, domain) };
    decode_status!(info, mr0)
}

/// 修改循环调度表的一项。
///
/// 请求参数、权限及行为见 [`DomainControlOp::ScheduleConfigure`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// `ctl` 须指向有效的 `DomainControl` 能力。调度变更不得破坏线程执行上下文。
#[inline]
pub unsafe fn domain_schedule_configure(
    ctl: Cap<DomainControl>,
    index: u64,
    domain: u64,
    duration: TimeNs,
) -> Result<()> {
    let info = MessageInfo::new(DomainControlOp::ScheduleConfigure.value(), 3);
    // SAFETY: 调用者保证目标能力及操作符合 UAPI。
    let (_, info, mr0, mr1) =
        unsafe { call3_2(ctl.erase(), info, index, domain, duration.value()) };
    decode_status!(info, mr0, mr1)
}

/// 选择起始项并立即结束当前域窗口。
///
/// 请求参数、权限及行为见 [`DomainControlOp::ScheduleSetStart`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`domain_schedule_configure`]。
#[inline]
pub unsafe fn domain_schedule_set_start(ctl: Cap<DomainControl>, index: u64) -> Result<()> {
    let info = MessageInfo::new(DomainControlOp::ScheduleSetStart.value(), 1);
    // SAFETY: 调用者保证目标能力及操作符合 UAPI。
    let (_, info, mr0, mr1) = unsafe { call1_2(ctl.erase(), info, index) };
    decode_status!(info, mr0, mr1)
}
