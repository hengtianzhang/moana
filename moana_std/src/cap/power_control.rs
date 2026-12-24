// SPDX-License-Identifier: Apache-2.0
//! Capability-based power management for this core and the system as a whole.

use moa_uapi::{Cap, MessageInfo};
pub use moa_uapi::{CpuState, PowerControl, PowerControlOp};

use super::error::{Error, Result, decode_status};
use crate::ipc::{call0_0, call1_1};

/// This core's suspend depth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SuspendMode {
    /// Preserve this core's context and wait for a wakeup interrupt.
    Light,
    /// Enter the board's deep sleep state once all other cores are offline.
    Deep,
}

unsafe fn command(cap: Cap<PowerControl>, op: PowerControlOp) -> Result<()> {
    let info = MessageInfo::new(op.value(), 0);
    let (_, reply) = unsafe { call0_0(cap.erase(), info) };
    decode_status!(reply)
}

/// Suspend this core until an interrupt is pending or the core wakes up.
///
/// Light sleep requires `WRITE`. Deep sleep requires `GRANT` and all other cores offline. A pending
/// bound notification can make this call succeed immediately. The caller can still
/// collect the notification.
///
/// # Errors
///
/// Returns [`Error::ResourceBusy`] if a task is ready, a scheduling deadline is at risk or another
/// core is online when requesting deep sleep. Returns [`Error::IllegalOperation`] if the caller
/// lacks permission, the board has no such state or firmware rejects the request.
///
/// # Safety
///
/// Provide a capability with the required rights and arrange a wake source. Before deep sleep, take
/// the other cores offline, stop MSI generation and drain outstanding MSIs.
/// Re-enable MSI after resume.
pub unsafe fn suspend(cap: Cap<PowerControl>, mode: SuspendMode) -> Result<()> {
    let op = match mode {
        SuspendMode::Light => PowerControlOp::SuspendLight,
        SuspendMode::Deep => PowerControlOp::SuspendDeep,
    };
    unsafe { command(cap, op) }
}

/// Take this core offline with `WRITE` permission. Another core brings it back via [`online`]. This
/// call returns when the calling thread resumes.
///
/// # Errors
///
/// Returns [`Error::ResourceBusy`] if work is pending or if no other core is online at the time of
/// the check. Returns [`Error::IllegalOperation`] when privileges are insufficient or
/// firmware denies shutdown.
///
/// # Safety
///
/// The capability must permit taking this core offline. Stop device interrupts and inter-core work
/// directed at this core and drain all in-flight MSIs.
pub unsafe fn offline(cap: Cap<PowerControl>) -> Result<()> {
    unsafe { command(cap, PowerControlOp::Offline) }
}

/// Read the processor's PSCI power state by logical core ID. Logical cores in suspend state may
/// still report [`CpuState::Online`].
///
/// # Errors
///
/// Returns [`Error::InvalidArgument`] with parameter index 0 if the logical CPU ID is out of range.
/// Returns [`Error::IllegalOperation`] when permission is insufficient or firmware query fails.
///
/// # Safety
///
/// The capability slot must hold `READ` permission.
pub unsafe fn cpu_state(cap: Cap<PowerControl>, cpu: u64) -> Result<CpuState> {
    let info = MessageInfo::new(PowerControlOp::CpuState.value(), 1);
    let (_, reply, state) = unsafe { call1_1(cap.erase(), info, cpu) };
    decode_status!(reply, state => {
        if reply.nr_mrs() != 1 { return Err(Error::InvalidReply); }
        CpuState::try_from(state).ok_or(Error::InvalidReply)
    })
}

/// Request that a core come online by logical core ID. Success means the firmware accepted the
/// request. For confirmation that user code has resumed, have the target notify the caller after
/// [`offline`] returns.
///
/// # Errors
///
/// Returns [`Error::ResourceBusy`] when the target core is online or being powered on. Returns
/// [`Error::InvalidArgument`] if the logical CPU ID is out of range. Returns
/// [`Error::IllegalOperation`] when permissions are insufficient or the firmware
/// cannot start the target core.
///
/// # Safety
///
/// The capability slot must grant `GRANT` permission. The target core must have finished going
/// offline in this cycle.
pub unsafe fn online(cap: Cap<PowerControl>, cpu: u64) -> Result<()> {
    let info = MessageInfo::new(PowerControlOp::Online.value(), 1);
    let (_, reply, word) = unsafe { call1_1(cap.erase(), info, cpu) };
    decode_status!(reply, word)
}

/// Request a system shutdown. This call never returns on success.
///
/// # Errors
///
/// Returns [`Error::IllegalOperation`] if permission is missing or firmware fails to shut down.
///
/// # Safety
///
/// The capability must grant `GRANT_REPLY`, and the caller must have completed shutdown preparation
/// for all cores and devices.
pub unsafe fn system_off(cap: Cap<PowerControl>) -> Result<()> {
    unsafe { command(cap, PowerControlOp::SystemOff) }
}

/// Request a cold reset of the entire system. This call never returns on success.
///
/// # Errors
///
/// Returns [`Error::IllegalOperation`] when permissions are insufficient or firmware
/// does not perform a reset.
///
/// # Safety
///
/// The capability must grant `GRANT_REPLY`, and the caller must have completed all core and device
/// reset preparations.
pub unsafe fn system_reset(cap: Cap<PowerControl>) -> Result<()> {
    unsafe { command(cap, PowerControlOp::SystemReset) }
}
