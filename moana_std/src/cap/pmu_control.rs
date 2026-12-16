//! 本核 PMU 测量的授权和配置。

use moa_uapi::{Cap, IpcBuffer, MessageInfo, PmuContext, PmuContextOp, PmuControlOp, PmuEvent};
pub use moa_uapi::{PmuControl, PmuScope};

use super::error::{Error, Result, decode_status};
use crate::ipc::{call4_2, ipc_buffer};

/// 授权并配置线程或整核测量，成功后清零计数。
///
/// 停止计数后可重复配置，事件数须在 1 至 Retype 分配的容量之间。
/// 已经持有此上下文副本的调用者也能访问新配置的测量。
/// 通用事件从 [`RootBootInfo::pmu_events`](crate::boot::RootBootInfo::pmu_events) 获取。
/// 位图范围之外的编号须依据实际 CPU 的手册确认支持情况。
///
/// # Errors
/// 权限、目标或事件不合法，或上下文正在计数时返回错误。
/// 事件数超出范围时返回 [`Error::OutOfRange`]。
/// 本核未启用 PMU 时返回 [`Error::IllegalOperation`]。
///
/// # Safety
/// 调用线程须独占有效的 IPC buffer，内核须能读取。事件切片须独立于缓冲区。
#[inline]
pub unsafe fn pmu_configure(
    control: Cap<PmuControl>,
    pmu: Cap<PmuContext>,
    scope: &PmuScope,
    events: &[PmuEvent],
) -> Result<()> {
    if !(1..=PmuContextOp::MAX_COUNTERS).contains(&events.len()) {
        return Err(Error::OutOfRange { min: 1, max: PmuContextOp::MAX_COUNTERS as u64 });
    }
    let mut mr = [events.len() as u64, 0, 0, 0];
    for (dst, event) in mr[1..].iter_mut().zip(events) {
        *dst = u64::from(event.value());
    }
    // SAFETY: 调用方独占缓冲区，附带能力和后续消息字按 ABI 写入。
    let buffer = unsafe { IpcBuffer::from_ptr(ipc_buffer()) };
    buffer.set_cap(0, pmu);
    let caps = match *scope {
        PmuScope::Core => 1,
        PmuScope::Thread(tcb) => {
            buffer.set_cap(1, tcb);
            2
        },
    };
    for (dst, event) in buffer.msg[4..].iter_mut().zip(events.iter().skip(3)) {
        *dst = u64::from(event.value());
    }
    let info = MessageInfo::with_caps(PmuControlOp::Configure.value(), caps, mr[0] + 1);
    let (_, info, a, b) = unsafe { call4_2(control.erase(), info, mr[0], mr[1], mr[2], mr[3]) };
    decode_status!(info, a, b)
}
