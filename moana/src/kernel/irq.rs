// SPDX-License-Identifier: Apache-2.0
//! Deliver device interrupts and handle thread scheduling.

use moa_boot::FIRST_LPI;

use super::KernelState;
use crate::arch::SgiTarget;
use crate::config::KernelConfig;
use crate::object::{IrqState, IrqStatus, NotificationCap};

/// Interrupt controller and delivery status for each interrupt number in this core.
#[derive(Debug)]
pub(crate) struct Interrupts {
    /// Private interrupt controller data passed during loader handoff, stored in resident RAM.
    pub(crate) irqchip_data: &'static [u8],
    /// SGI destinations ordered by logical core number in `GICv3`.
    pub(crate) sgi_targets: &'static [SgiTarget],
    /// Number of SGI target groups that can be formed by the startup topology.
    pub(crate) sgi_groups: usize,
    pub(crate) lines: &'static mut [*mut IrqState],
    pub(crate) routed_spis: &'static [u32],
    pub(crate) lpi_base: u32,
    pub(crate) lpis: &'static mut [*mut IrqState],
}

impl Interrupts {
    pub(super) const fn new() -> Self {
        Self {
            irqchip_data: &[],
            sgi_targets: &[],
            sgi_groups: 0,
            lines: &mut [],
            routed_spis: &[],
            lpi_base: FIRST_LPI,
            lpis: &mut [],
        }
    }
}

pub(crate) const fn spi_is_routed(routes: &[u32], irq: usize) -> bool {
    routes[irq / 32] & (1 << (irq % 32)) != 0
}

impl KernelState {
    /// Deliver the IRQ to the bound notification object.
    ///
    /// # Safety
    ///
    /// This core has lowered the priority of interrupts and exclusively holds the state of
    /// interrupts still in active state.
    #[inline(always)]
    pub(crate) unsafe fn notify_irq<C: KernelConfig>(&mut self, state: &mut IrqState, token: u32) {
        state.status = IrqStatus::AwaitingAck(token);
        // SAFETY: The registered IRQ object keeps the notification capability alive.
        unsafe { self.signal_irq::<C>(state) };
    }

    /// Send a signal to the notification object bound to IRQ.
    ///
    /// # Safety
    ///
    /// Interrupt state and capability graph are exclusive to this core.
    #[inline(always)]
    pub(crate) unsafe fn signal_irq<C: KernelConfig>(&mut self, state: &IrqState) {
        // SAFETY: The MDB relationship keeps the notification object alive.
        unsafe {
            if let Some(cap) = NotificationCap::checked_from(&state.notification.cap) {
                self.send_signal(cap.notification::<C>(), cap.badge());
            }
        }
    }
}
