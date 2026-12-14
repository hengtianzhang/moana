//! 调度上下文的绑定、用量读取与让出。
//! 所有时间参数和结果均以纳秒表示。

use moa_time::TimeNs;
use moa_uapi::{Cap, IpcBuffer, MessageInfo, SchedContextOp};
pub use moa_uapi::{SchedBindable, SchedContext};

use super::error::{Result, decode_status};
use crate::ipc::{self, call0_0, call0_1};

/// 绑定到线程或通知对象。
///
/// # Errors
///
/// 请求约束及错误条件见 [`SchedContextOp::Bind`]。
///
/// # Safety
///
/// 调用期间，若 `sc` 解析到非空槽，该槽须持有 `SchedContext` 能力。
/// 调用线程的 TLS 和 IPC buffer 必须就绪，用户指针与内核绑定须指向同一块缓冲区。
/// 调用期间缓冲区须有效、可读写且独占，不得存在冲突的引用或映射别名访问。
/// 能力操作不得破坏存活的 Rust 内存、引用和线程执行上下文。
#[inline]
pub unsafe fn sched_context_bind(sc: Cap<SchedContext>, obj: Cap<SchedBindable>) -> Result<()> {
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe { IpcBuffer::from_ptr(ipc::ipc_buffer()).set_cap(0, obj) };
    let info = MessageInfo::with_caps(SchedContextOp::Bind.value(), 1, 0);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0) = unsafe { call0_1(sc.erase(), info) };
    decode_status!(info, mr0)
}

/// 解除 SC 的线程、通知对象及回复链关联。
///
/// # Errors
///
/// 请求约束及错误条件见 [`SchedContextOp::Unbind`]。
///
/// # Safety
///
/// `sc` 须指向有效的 `SchedContext` 能力。
/// 调用者须保证解除绑定后相关线程的执行和调度状态有效。
#[inline]
pub unsafe fn sched_context_unbind(sc: Cap<SchedContext>) -> Result<()> {
    let info = MessageInfo::new(SchedContextOp::Unbind.value(), 0);
    // SAFETY: 调用者保证目标能力及操作符合 UAPI。
    let (_, info) = unsafe { call0_0(sc.erase(), info) };
    decode_status!(info)
}

/// 只解除与指定对象的绑定。
///
/// # Errors
///
/// 请求约束及错误条件见 [`SchedContextOp::UnbindObject`]。
///
/// # Safety
///
/// 同 [`sched_context_bind`]。
#[inline]
pub unsafe fn sched_context_unbind_object(
    sc: Cap<SchedContext>,
    obj: Cap<SchedBindable>,
) -> Result<()> {
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe { IpcBuffer::from_ptr(ipc::ipc_buffer()).set_cap(0, obj) };
    let info = MessageInfo::with_caps(SchedContextOp::UnbindObject.value(), 1, 0);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0) = unsafe { call0_1(sc.erase(), info) };
    decode_status!(info, mr0)
}

/// 读取并扣除调度上下文已消耗的处理器时间，按纳秒返回。
///
/// # Errors
///
/// 请求约束及错误条件见 [`SchedContextOp::Consumed`]。
///
/// # Safety
///
/// `sc` 须指向有效的 `SchedContext` 能力。
#[inline]
pub unsafe fn sched_context_consumed(sc: Cap<SchedContext>) -> Result<TimeNs> {
    let info = MessageInfo::new(SchedContextOp::Consumed.value(), 0);
    // SAFETY: 调用者保证目标能力及操作符合 UAPI。
    let (_, info, mr0) = unsafe { call0_1(sc.erase(), info) };
    decode_status!(info => Ok(TimeNs::from(mr0)))
}

/// 请求调度指定上下文关联的线程，返回该上下文已消耗的处理器时间，单位为纳秒。
///
/// # Errors
///
/// 请求约束及错误条件见 [`SchedContextOp::YieldTo`]。
///
/// # Safety
///
/// `sc` 须指向有效的 `SchedContext` 能力，调用者须维护线程执行上下文。
#[inline]
pub unsafe fn sched_context_yield_to(sc: Cap<SchedContext>) -> Result<TimeNs> {
    let info = MessageInfo::new(SchedContextOp::YieldTo.value(), 0);
    // SAFETY: 调用者保证目标能力及操作符合 UAPI。
    let (_, info, mr0) = unsafe { call0_1(sc.erase(), info) };
    decode_status!(info => Ok(TimeNs::from(mr0)))
}
