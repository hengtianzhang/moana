//! This core PMU's authorization and configuration.

use moa_uapi::{Cap, IpcBuffer, MessageInfo, PmuContext, PmuContextOp, PmuControlOp, PmuEvent};
pub use moa_uapi::{PmuControl, PmuScope};

use super::error::{Error, Result, decode_status};
use crate::ipc::{call4_2, ipc_buffer};

/// Authorize and configure thread or full-core measurement. Clear the counter after success.
///
/// After counting stops, reconfiguration is allowed. The event count must be between 1 and the
/// capacity allocated by Retype.
/// The caller already holding a copy of this context can also access the newly configured
/// measurements.
/// General events are obtained from
/// [`RootBootInfo::pmu_events`](crate::boot::RootBootInfo::pmu_events).
/// Indices outside bitmap range must be verified for support according to the actual CPU handbook.
///
/// # Errors
///
/// Invalid permissions, target, or event, or error returned when context is being counted.
/// Returns [`Error::OutOfRange`] when the event count is out of range.
/// This core returns [`Error::IllegalOperation`] when PMU is not enabled.
///
/// # Safety
///
/// The calling thread must exclusively hold a valid IPC buffer that the kernel can read. The event
/// slice must be independent of the buffer.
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
    // SAFETY: Caller exclusively owns the buffer, writing capability and subsequent message words
    // according to the ABI.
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
