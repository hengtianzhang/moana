//! 调度预算的配置，直接按 UAPI 编码并调用 `sys`。
//! 所有时间参数和结果均以纳秒表示。

use moa_uapi::{Badge, Cap, IpcBuffer, MessageInfo, SchedContext, SchedControlOp, Time};
pub use moa_uapi::{SchedContextFlags, SchedControl};

use super::error::{Result, decode_status};
use crate::ipc::ipc_buffer;
use crate::sys;

/// 调度上下文的预算配置，所有时间均以纳秒表示。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SchedParams {
    /// 每周期预算。
    pub budget: Time,
    /// 补充周期。
    pub period: Time,
    /// 额外补充记录数量。
    pub extra_refills: u64,
    /// 超时故障的标识。
    pub badge: Badge,
    /// 调度标志。
    pub flags: SchedContextFlags,
}

/// 配置调度上下文的预算、周期、补充项容量和超时标识。
///
/// 请求参数、权限及行为见 [`SchedControlOp::Configure`]。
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
pub unsafe fn sched_control_configure(
    ctl: Cap<SchedControl>,
    sc: Cap<SchedContext>,
    params: SchedParams,
) -> Result<()> {
    let ptr = ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ptr);
        buffer.set_mr(4, params.flags.value());
        buffer.set_cap(0, sc);
    }
    let info = MessageInfo::new(SchedControlOp::Configure.value(), 0, 1, 5);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) = unsafe {
        sys::call(
            ctl.erase(),
            info,
            params.budget.value(),
            params.period.value(),
            params.extra_refills,
            params.badge.value(),
        )
    };
    // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
    unsafe { decode_status(ptr, info, mr0, mr1, mr2, mr3) }
}
