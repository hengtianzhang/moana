//! Start, stop, and read this core's PMU counter context.

use moa_uapi::{Cap, IpcBuffer, MessageInfo, PmuContextOp};
pub use moa_uapi::{PmuContext, PmuCount, PmuEvent};

use super::error::{Error, Result, decode_status};
use crate::ipc::{call0_0, call1_1, ipc_buffer};

/// Start the entire counter group from zero.
///
/// # Errors
///
/// Returns an error if a measurement conflict is detected, the configuration is missing, the target
/// thread has been destroyed, or Write permission is not available.
///
/// # Safety
///
/// The caller must coordinate the execution scope of the tested thread and the start and end points
/// of the current count.
#[inline]
pub unsafe fn pmu_start(pmu: Cap<PmuContext>) -> Result<()> {
    let info = MessageInfo::new(PmuContextOp::Start.value(), 0);
    let (_, info) = unsafe { call0_0(pmu.erase(), info) };
    decode_status!(info)
}

/// Stop counting and retain the accumulated result.
///
/// # Errors
///
/// Returns an error if write permissions are not configured or missing.
///
/// # Safety
///
/// The caller must coordinate measurements for the same context.
#[inline]
pub unsafe fn pmu_stop(pmu: Cap<PmuContext>) -> Result<()> {
    let info = MessageInfo::new(PmuContextOp::Stop.value(), 0);
    let (_, info) = unsafe { call0_0(pmu.erase(), info) };
    decode_status!(info)
}

/// Read count in configuration order, return the number of writes performed. The count maintains
/// its original enable/disable state.
///
/// # Errors
///
/// Returns an error if not configured, insufficient capacity, lacks Read permission, or lacks a
/// writable IPC buffer.
///
/// # Safety
///
/// The calling thread must exclusively hold a valid IPC buffer, and the kernel must be able to
/// write to it.
/// The output slice must be independent of the IPC buffer.
#[inline]
pub unsafe fn pmu_read(pmu: Cap<PmuContext>, output: &mut [PmuCount]) -> Result<usize> {
    let info = MessageInfo::new(PmuContextOp::Read.value(), 1);
    // SAFETY: Caller exclusively owns the IPC buffer and provides valid output capacity.
    let (_, info, len) = unsafe { call1_1(pmu.erase(), info, output.len() as u64) };
    decode_status!(info, len)?;
    if info.nr_mrs() != 1 || len > output.len() as u64 || len > PmuContextOp::MAX_COUNTERS as u64 {
        return Err(Error::InvalidReply);
    }
    let len = usize::try_from(len).map_err(|_| Error::InvalidReply)?;
    if len != 0 {
        // SAFETY: The kernel has written the response, and the output slice does not overlap with
        // the IPC buffer owned by the caller.
        let buffer = unsafe { IpcBuffer::from_ptr(ipc_buffer()) };
        let (records, _) = buffer.msg.as_chunks::<2>();
        for (count, words) in output[..len].iter_mut().zip(records) {
            count.event = PmuEvent::from(u16::try_from(words[0]).map_err(|_| Error::InvalidReply)?);
            count.count = words[1];
        }
    }
    Ok(len)
}
