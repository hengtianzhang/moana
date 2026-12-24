// SPDX-License-Identifier: Apache-2.0
//! Configure interrupt handlers and interprocessor signals.

use moa_types::{newtype, repr_enum};

newtype! {
    /// GIC software-generated interrupt number in `0..=15`.
    pub struct IpiNumber(u64), range = 0..=15;
}

repr_enum! {
    /// Methods on an [`IrqControl`](crate::IrqControl) capability.
    ///
    /// Pass the target capability in `x0` to [`Syscall::Call`](crate::Syscall::Call). The reply
    /// label carries an [`ErrorCode`](crate::ErrorCode). On success, the capability is configured
    /// in place. The reply contains no words or capabilities. An unknown label or an already
    /// configured object returns `IllegalOperation`. Return `TruncatedMessage` if the message word
    /// or attached capability is insufficient. Returns an `InvalidCapability` error for object type
    /// mismatch with parameter index 0.
    pub enum IrqControlOp: u64, start = 1, step = 1 {
        /// Claim an INTID for an unconfigured `IrqHandler` and preserve its trigger mode.
        ///
        /// ```text
        /// pub fn irq_control_configure_handler(ctl: Cap<IrqControl>, handler: Cap<IrqHandler>,
        ///     irq: u64) -> ErrorCode;
        /// ```
        ///
        /// Use `MessageInfo::with_caps(1, 1, 1)`, MR0 is `irq`, and capability 0 is a `handler`
        /// created via [`Retype`](crate::UntypedOp::Retype). Returns a `RangeError` when a regular
        /// interrupt is out of platform range, or when an LPI is out of range for this core. Return
        /// `RevokeFirst` when already claimed, held by the kernel, or SPI not routed to this core.
        ConfigureHandler,
        /// Assign a number and target core set to unconfigured `IpiSignal`.
        ///
        /// ```text
        /// pub fn irq_control_configure_ipi_signal(ctl: Cap<IrqControl>, signal: Cap<IpiSignal>,
        ///     number: IpiNumber, cpumask: &[u64]) -> ErrorCode;
        /// ```
        ///
        /// Use `MessageInfo::with_caps(2, 1, 1 + cpumask.len() as u64)`. Pass `number` in MR0 and
        /// the mask in MR1 onward. Attach the `signal` created by
        /// [`Retype`](crate::UntypedOp::Retype) at index 0. The request must fit in
        /// [`MessageInfo::MAX_MRS`](crate::MessageInfo::MAX_MRS).
        ///
        /// Index the mask by logical CPU ID. Core `n` uses bit `n % 64` in word `n / 64`. Supply
        /// one word per 64 boot CPUs, rounding up. The kernel resolves targets
        /// through the boot CPU map.
        ///
        /// A short mask returns `TruncatedMessage`. An oversized mask, an empty target set or a bit
        /// beyond the last CPU returns `InvalidArgument` at argument 1. An out-of-range interrupt
        /// number returns `RangeError`. Platforms without IPI support return `IllegalOperation`.
        ///
        /// Encode the kernel-validated target set into `IpiSignal` on success.
        /// Multiple objects can be configured for the same number, with each object's target set
        /// being identical or distinct.
        /// The receiver's handler is enabled individually via
        /// [`ConfigureHandler`](Self::ConfigureHandler).
        ConfigureIpiSignal,
    }
}
