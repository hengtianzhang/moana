// SPDX-License-Identifier: Apache-2.0
//! 基于能力的本核及整机电源管理。

use moa_uapi::{Cap, MessageInfo};
pub use moa_uapi::{CpuState, PowerManage, PowerManageOp};

use super::error::{Error, Result, decode_status};
use crate::ipc::{call0_0, call1_1};

/// 本核请求的挂起深度。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SuspendMode {
    /// 保留本核现场并等待唤醒中断。
    Light,
    /// 其余核下线后请求板型定义的深睡。
    Deep,
}

unsafe fn command(cap: Cap<PowerManage>, op: PowerManageOp) -> Result<()> {
    let info = MessageInfo::new(op.value(), 0, 0, 0);
    let (_, reply) = unsafe { call0_0(cap.erase(), info) };
    decode_status!(reply)
}

/// 挂起本核，遇到待处理中断或唤醒后返回。
/// 浅睡需要 `WRITE` 权限。深睡需要 `GRANT` 权限，其他核须已下线。
/// 已送达的绑定通知可以使本次调用提前成功返回，通知仍可领取。
///
/// # Errors
///
/// 有就绪任务、无法保证调度截止点或深睡时仍有其他核在线，可返回 [`Error::ResourceBusy`]。
/// 权限不足、板型未配置该模式或固件拒绝挂起时返回 [`Error::IllegalOperation`]。
///
/// # Safety
///
/// 能力槽须持有相应权限。调用者须准备好唤醒源及设备，
/// 并在深睡期间协调其他应用保持各核下线。
pub unsafe fn suspend(cap: Cap<PowerManage>, mode: SuspendMode) -> Result<()> {
    let op = match mode {
        SuspendMode::Light => PowerManageOp::SuspendLight,
        SuspendMode::Deep => PowerManageOp::SuspendDeep,
    };
    unsafe { command(cap, op) }
}

/// 以 `WRITE` 权限下线本核。其他核通过 [`online`] 将其重新上线，调用线程恢复后返回。
///
/// # Errors
///
/// 有待处理工作或查询时其余核均未在线时，返回 [`Error::ResourceBusy`]。
/// 权限不足或固件拒绝下线时返回 [`Error::IllegalOperation`]。
///
/// # Safety
///
/// 能力须允许本核下线，调用者须停用本核设备并协调其他核停止发往本核的工作。
pub unsafe fn offline(cap: Cap<PowerManage>) -> Result<()> {
    unsafe { command(cap, PowerManageOp::Offline) }
}

/// 按逻辑核号读取处理器的 PSCI 电源状态。挂起中的核仍可报告 [`CpuState::Online`]。
///
/// # Errors
///
/// 核号越界时返回参数序号为 0 的 [`Error::InvalidArgument`]。
/// 权限不足或固件查询失败时返回 [`Error::IllegalOperation`]。
///
/// # Safety
///
/// 能力槽须持有 `READ` 权限。
pub unsafe fn cpu_state(cap: Cap<PowerManage>, cpu: u64) -> Result<CpuState> {
    let info = MessageInfo::new(PowerManageOp::CpuState.value(), 0, 0, 1);
    let (_, reply, state) = unsafe { call1_1(cap.erase(), info, cpu) };
    decode_status!(reply, state => {
        if reply.nr_mrs() != 1 { return Err(Error::InvalidReply); }
        CpuState::try_from(state).ok_or(Error::InvalidReply)
    })
}

/// 按逻辑核号请求上线。成功返回表示固件已接受请求。
/// 需要等待应用恢复时，由目标应用在 [`offline`] 返回后通知发起者。
///
/// # Errors
///
/// 目标核已在线或正在上电时返回 [`Error::ResourceBusy`]。
/// 核号越界时返回 [`Error::InvalidArgument`]。
/// 权限不足或固件无法启动目标核时返回 [`Error::IllegalOperation`]。
///
/// # Safety
///
/// 能力槽须持有 `GRANT` 权限，目标核须已完成本轮下线。
pub unsafe fn online(cap: Cap<PowerManage>, cpu: u64) -> Result<()> {
    let info = MessageInfo::new(PowerManageOp::Online.value(), 0, 0, 1);
    let (_, reply, word) = unsafe { call1_1(cap.erase(), info, cpu) };
    decode_status!(reply, word)
}

/// 请求关闭整机，成功时不返回。
///
/// # Errors
///
/// 权限不足或固件未执行关机时返回 [`Error::IllegalOperation`]。
///
/// # Safety
///
/// 能力槽须持有 `GRANT_REPLY` 权限，调用者须已完成所有核和设备的关机准备。
pub unsafe fn system_off(cap: Cap<PowerManage>) -> Result<()> {
    unsafe { command(cap, PowerManageOp::SystemOff) }
}

/// 请求冷复位整机，成功时不返回。
///
/// # Errors
///
/// 权限不足或固件未执行复位时返回 [`Error::IllegalOperation`]。
///
/// # Safety
///
/// 能力槽须持有 `GRANT_REPLY` 权限，调用者须已完成所有核和设备的复位准备。
pub unsafe fn system_reset(cap: Cap<PowerManage>) -> Result<()> {
    unsafe { command(cap, PowerManageOp::SystemReset) }
}
