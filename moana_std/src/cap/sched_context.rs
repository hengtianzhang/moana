//! 调度上下文的绑定、用量读取与让出，直接按 UAPI 编码并调用 `sys`。
//! 所有时间参数和结果均以纳秒表示。

use moa_time::TimeNs;
use moa_uapi::{Cap, IpcBuffer, MessageInfo, SchedContextOp};
pub use moa_uapi::{SchedBindable, SchedContext};

use super::error::{Result, decode_status};
use crate::ipc::{call0_0, call0_1, ipc_buffer};

/// 绑定到线程或通知对象。
///
/// 请求参数、权限及行为见 [`SchedContextOp::Bind`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 调用期间，若 `sc` 解析到非空槽，该槽须持有 `SchedContext` 能力。
/// 调用线程的 TLS 和 IPC buffer 必须就绪，用户指针与内核绑定须指向同一块缓冲区。
/// 调用期间缓冲区须有效、可读写且独占，不得存在冲突的引用或映射别名访问。
/// 能力操作不得破坏存活的 Rust 内存、引用和线程执行上下文。
#[inline]
pub unsafe fn sched_context_bind(sc: Cap<SchedContext>, obj: Cap<SchedBindable>) -> Result<()> {
    let ptr = ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ptr);
        buffer.set_cap(0, obj);
    }
    let info = MessageInfo::new(SchedContextOp::Bind.value(), 0, 1, 0);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0) = unsafe { call0_1(sc.erase(), info) };
    decode_status!(info, mr0)
}

/// 解除 SC 的线程、通知对象及回复链关联。
///
/// 请求参数、权限及行为见 [`SchedContextOp::Unbind`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// `sc` 须指向有效的 `SchedContext` 能力。
/// 调用者须保证解除绑定后相关线程的执行和调度状态有效。
#[inline]
pub unsafe fn sched_context_unbind(sc: Cap<SchedContext>) -> Result<()> {
    let info = MessageInfo::new(SchedContextOp::Unbind.value(), 0, 0, 0);
    // SAFETY: 调用者保证目标能力及操作符合 UAPI。
    let (_, info) = unsafe { call0_0(sc.erase(), info) };
    decode_status!(info)
}

/// 只解除与指定对象的绑定。
///
/// 请求参数、权限及行为见 [`SchedContextOp::UnbindObject`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`sched_context_bind`]。
#[inline]
pub unsafe fn sched_context_unbind_object(
    sc: Cap<SchedContext>,
    obj: Cap<SchedBindable>,
) -> Result<()> {
    let ptr = ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ptr);
        buffer.set_cap(0, obj);
    }
    let info = MessageInfo::new(SchedContextOp::UnbindObject.value(), 0, 1, 0);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0) = unsafe { call0_1(sc.erase(), info) };
    decode_status!(info, mr0)
}

/// 调用 [`SchedContextOp::Consumed`]，结果以纳秒计。
///
/// 成功值直接取自回复 MR0，不写回 IPC buffer。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// `sc` 须指向有效的 `SchedContext` 能力。
#[inline]
pub unsafe fn sched_context_consumed(sc: Cap<SchedContext>) -> Result<TimeNs> {
    let info = MessageInfo::new(SchedContextOp::Consumed.value(), 0, 0, 0);
    // SAFETY: 调用者保证目标能力及操作符合 UAPI。
    let (_, info, mr0) = unsafe { call0_1(sc.erase(), info) };
    decode_status!(info => Ok(TimeNs::from(mr0)))
}

/// 调用 [`SchedContextOp::YieldTo`]，结果以纳秒计。
///
/// 成功值直接取自回复 MR0，不写回 IPC buffer。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// `sc` 须指向有效的 `SchedContext` 能力，调用者须维护线程执行上下文。
#[inline]
pub unsafe fn sched_context_yield_to(sc: Cap<SchedContext>) -> Result<TimeNs> {
    let info = MessageInfo::new(SchedContextOp::YieldTo.value(), 0, 0, 0);
    // SAFETY: 调用者保证目标能力及操作符合 UAPI。
    let (_, info, mr0) = unsafe { call0_1(sc.erase(), info) };
    decode_status!(info => Ok(TimeNs::from(mr0)))
}
