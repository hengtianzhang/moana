//! 本核 PMU 计数上下文的启停与读取。

use moa_uapi::{Cap, IpcBuffer, MessageInfo, PmuContextOp};
pub use moa_uapi::{PmuContext, PmuCount, PmuEvent};

use super::error::{Error, Result, decode_status};
use crate::ipc::{call0_0, call1_1, ipc_buffer};

/// 从零启动整组计数。
///
/// # Errors
/// 测量冲突、未配置、目标线程已销毁或缺少 Write 权限时返回错误。
///
/// # Safety
/// 调用者须协调被测线程的执行范围和本次计数的起止点。
#[inline]
pub unsafe fn pmu_start(pmu: Cap<PmuContext>) -> Result<()> {
    let info = MessageInfo::new(PmuContextOp::Start.value(), 0);
    let (_, info) = unsafe { call0_0(pmu.erase(), info) };
    decode_status!(info)
}

/// 停止计数并保留累计结果。
///
/// # Errors
/// 未配置或缺少 Write 权限时返回错误。
///
/// # Safety
/// 调用者须协调对同一上下文的测量。
#[inline]
pub unsafe fn pmu_stop(pmu: Cap<PmuContext>) -> Result<()> {
    let info = MessageInfo::new(PmuContextOp::Stop.value(), 0);
    let (_, info) = unsafe { call0_0(pmu.erase(), info) };
    decode_status!(info)
}

/// 按配置顺序读取计数，返回写入的结果数。计数保持原先的启停状态。
///
/// # Errors
/// 未配置、容量不足、缺少 Read 权限或缺少可写 IPC buffer 时返回错误。
///
/// # Safety
/// 调用线程须独占有效的 IPC buffer，内核须能写入。
/// 输出切片须独立于 IPC buffer。
#[inline]
pub unsafe fn pmu_read(pmu: Cap<PmuContext>, output: &mut [PmuCount]) -> Result<usize> {
    let info = MessageInfo::new(PmuContextOp::Read.value(), 1);
    // SAFETY: 调用者独占 IPC buffer 并提供有效输出容量。
    let (_, info, len) = unsafe { call1_1(pmu.erase(), info, output.len() as u64) };
    decode_status!(info, len)?;
    if info.nr_mrs() != 1 || len > output.len() as u64 || len > PmuContextOp::MAX_COUNTERS as u64 {
        return Err(Error::InvalidReply);
    }
    let len = usize::try_from(len).map_err(|_| Error::InvalidReply)?;
    if len != 0 {
        // SAFETY: 内核已写入回复，输出切片与调用方独占的 IPC buffer 不重叠。
        let buffer = unsafe { IpcBuffer::from_ptr(ipc_buffer()) };
        let (records, _) = buffer.msg.as_chunks::<2>();
        for (count, words) in output[..len].iter_mut().zip(records) {
            count.event = PmuEvent::from(u16::try_from(words[0]).map_err(|_| Error::InvalidReply)?);
            count.count = words[1];
        }
    }
    Ok(len)
}
