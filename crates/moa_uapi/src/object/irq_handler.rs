// SPDX-License-Identifier: Apache-2.0
//! Binding and confirmation of interrupt notifications.

use moa_types::repr_enum;

repr_enum! {
    /// Methods on an [`IrqHandler`](crate::IrqHandler) capability.
    ///
    /// Pass the target capability in `x0` to [`Syscall::Call`](crate::Syscall::Call). The reply
    /// label carries an [`ErrorCode`](crate::ErrorCode). On success, `x0` is zero and the reply
    /// contains no message words or capabilities. Copies of capability for the same interrupt share
    /// notification binding and acknowledgment states. Unknown labels return `IllegalOperation`. A
    /// missing capability returns `TruncatedMessage`.
    pub enum IrqHandlerOp: u64, start = 1, step = 1 {
        /// Set up Notification to send a signal when an interrupt arrives.
        ///
        /// ```text
        /// pub fn irq_handler_set_notification(handler: Cap<IrqHandler>,
        ///     ntfn: Cap<Notification>) -> ErrorCode;
        /// ```
        ///
        /// Use `MessageInfo::with_caps(1, 1, 0)`. Attach `ntfn` at index 0. The Notification
        /// must have Write permission. Otherwise, return `InvalidCapability`. The kernel retains
        /// the capability and badge, replaces the original binding. Upon interrupt arrival, it
        /// issues a notification based on this badge. Signals from multiple interrupts may be
        /// merged, and do not represent exact interrupt counts. This call does not imply Ack.
        SetNotification,
        /// Acknowledge interrupt.
        ///
        /// `pub fn irq_handler_ack(handler: Cap<IrqHandler>) -> ErrorCode;`
        ///
        /// Use `MessageInfo::new(2, 0)`. First confirm unmasking of regular interrupts, then
        /// acknowledge completion and deactivation upon processing. The driver must first clear the
        /// interrupt source on the device side, as a persistently asserted level may immediately
        /// re-trigger. LPI Acknowledgement succeeds directly.
        Ack,
        /// Unbind the notification object.
        ///
        /// `pub fn irq_handler_clear(handler: Cap<IrqHandler>) -> ErrorCode;`
        ///
        /// Use `MessageInfo::new(3, 0)`. Succeeds even without binding. Does not imply Ack. Does
        /// not clear the accumulated badge in Notification. Vector delivery must be masked on the
        /// device side prior to unbinding the LPI.
        Clear,
    }
}
