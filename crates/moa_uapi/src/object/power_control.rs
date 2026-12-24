// SPDX-License-Identifier: Apache-2.0
//! Methods and return states for power management capability.

use moa_types::repr_enum;

use crate::CapRights;

repr_enum! {
    /// PSCI `AFFINITY_INFO` at affinity level 0 returns the processor power state.
    pub enum CpuState: u64, start = 0, step = 1 {
        /// Firmware reports ON, including a standby state that can be woken by an interrupt.
        Online,
        /// Firmware reports OFF.
        Off,
        /// Firmware has accepted `CPU_ON`, the target core is powering up.
        Starting,
    }
}

repr_enum! {
    /// Power management methods on [`PowerControl`](crate::PowerControl).
    ///
    /// Pass `cap` in `x0`, put the method number in the request label and attach no capabilities.
    /// [`Call`](crate::Syscall::Call) returns an [`ErrorCode`](crate::ErrorCode)
    /// in the reply label.
    ///
    /// Each root task starts with all four rights. Use `CNode` Copy or Mint to derive a subset. A
    /// missing [required right](Self::required_right) returns `IllegalOperation`.
    pub enum PowerControlOp: u64, start = 1, step = 1 {
        /// Enter standby with `WRITE` permission and preserve this core's context.
        ///
        /// `pub fn suspend_light(cap: Cap<PowerControl>) -> ErrorCode;`
        ///
        /// The standard library initiates the call via `suspend(cap, SuspendMode::Light)`. Use
        /// `MessageInfo::new(1, 0)`, successful reply with no MR.
        SuspendLight,
        /// Use `GRANT` to enter the board's powerdown state after all other cores go offline.
        ///
        /// `pub fn suspend_deep(cap: Cap<PowerControl>) -> ErrorCode;`
        ///
        /// The standard library initiates a call via `suspend(cap, SuspendMode::Deep)`. Use
        /// `MessageInfo::new(2, 0)`, successful reply contains no MR.
        SuspendDeep,
        /// Take this core offline with `WRITE` permission. The call returns when another core
        /// brings it online and the original thread resumes. If no other core is online at the
        /// check, return `ResourceBusy`. The application coordinates shutdown order.
        ///
        /// `pub fn offline(cap: Cap<PowerControl>) -> ErrorCode;`
        ///
        /// Use `MessageInfo::new(3, 0)`, successful reply contains no MR.
        Offline,
        /// Query the power state of the target core with `READ` permission.
        ///
        /// `pub fn cpu_state(cap: Cap<PowerControl>, cpu: u64) -> (ErrorCode, CpuState);`
        ///
        /// Use `MessageInfo::new(4, 1)`, with MR0 set to logical core number `cpu`. Successfully
        /// replies with one MR. MR0 contains the encoded value of [`CpuState`].
        CpuState,
        /// Use `GRANT` to bring an offline core back online.
        ///
        /// `pub fn online(cap: Cap<PowerControl>, cpu: u64) -> ErrorCode;`
        ///
        /// Use `MessageInfo::new(5, 1)`, MR0 holds the logical core number `cpu`. After receiving a
        /// startup request, firmware returns success, with the reply containing no MR.
        Online,
        /// Shut down the entire system with `GRANT_REPLY` privilege.
        ///
        /// `pub fn system_off(cap: Cap<PowerControl>) -> ErrorCode;`
        ///
        /// Use `MessageInfo::new(6, 0)`. Does not return on successful shutdown. Returns
        /// an error code on failure.
        SystemOff,
        /// Reset the entire system with `GRANT_REPLY` privilege.
        ///
        /// `pub fn system_reset(cap: Cap<PowerControl>) -> ErrorCode;`
        ///
        /// Use `MessageInfo::new(7, 0)`. Returns nothing on successful reset. Returns
        /// an error code on failure.
        SystemReset,
    }
}

impl PowerControlOp {
    /// Power management permission bits required to invoke this method.
    pub const fn required_right(self) -> CapRights {
        match self {
            Self::CpuState => CapRights::READ,
            Self::SuspendLight | Self::Offline => CapRights::WRITE,
            Self::SuspendDeep | Self::Online => CapRights::GRANT,
            Self::SystemOff | Self::SystemReset => CapRights::GRANT_REPLY,
        }
    }
}
