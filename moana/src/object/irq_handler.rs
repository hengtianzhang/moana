// SPDX-License-Identifier: Apache-2.0
//! IRQ handling objects, notification binding, and interrupt number allocation and release.

use core::ptr;

use moa_boot::{FIRST_LPI, FIRST_SPI};
use moa_uapi::{CapRights, ErrorCode, IrqHandlerOp, PhysAddr};

use super::Tcb;
use crate::arch;
use crate::config::KernelConfig;
use crate::kernel::{Cap, CapabilityKind, CapabilitySlot, KernelState, RawCap, spi_is_routed};
use crate::syscall::{Invocation, InvocationError, Result};

#[derive(Debug)]
#[repr(u32)]
pub(crate) enum IrqStatus {
    /// Before first enable, or after power transition converts interrupt to masked state. Retype
    /// clearing yields this state.
    Disabled = 0,
    Enabled,
    /// Lowered priority. Retained IAR original token for user ACK to deactivate.
    AwaitingAck(u32),
}

#[derive(Debug)]
pub(crate) struct IrqState {
    pub(crate) status: IrqStatus,
    pub(crate) notification: CapabilitySlot,
}

pub(crate) type IrqHandlerCap = Cap<{ CapabilityKind::IrqHandler }>;

impl IrqHandlerCap {
    const CONFIGURED_BIT: u8 = 1 << 6;

    /// # Safety
    ///
    /// The physical address must point to an exclusive IRQ state object.
    pub(crate) const unsafe fn new_unconfigured(physical: PhysAddr) -> Self {
        // SAFETY: The caller guarantees that the backing object is valid and the
        // IRQ is not yet registered.
        unsafe { Self::new_with_rights_phys(CapRights::ALL, physical) }
    }

    /// # Safety
    ///
    /// The IRQ state object must be registered to the specified INTID.
    const unsafe fn new_configured(physical: PhysAddr, intid: u64) -> Self {
        // SAFETY: The caller guarantees that the address and INTID correspond to an already
        // registered IRQ state.
        unsafe { Self::new(CapRights::ALL, Self::CONFIGURED_BIT, physical, intid) }
    }

    #[inline(always)]
    pub(crate) const fn is_configured(&self) -> bool {
        self.meta_private() & Self::CONFIGURED_BIT != 0
    }

    #[inline(always)]
    pub(crate) const fn try_from_configured(raw: &RawCap) -> Option<&Self> {
        if raw.has_kind_flag(CapabilityKind::IrqHandler, Self::CONFIGURED_BIT) {
            // SAFETY: Mask comparison has verified the type and configuration bits.
            Some(unsafe { Self::unchecked_from(raw) })
        } else {
            None
        }
    }

    const fn state<C: KernelConfig>(&self) -> *mut IrqState {
        self.as_raw().pointer::<C, _>()
    }

    const fn intid(&self) -> u32 {
        self.as_raw().data().truncate()
    }
}

impl KernelState {
    pub(super) unsafe fn configure_irq_handler<C: KernelConfig>(
        &mut self,
        request: &Invocation,
    ) -> Result<()> {
        request.require(1, 1)?;
        // SAFETY: Validate the hardware range, ownership, and backing object
        // before publishing IRQ state.
        unsafe {
            let handler: &IrqHandlerCap = request.typed_cap(0)?;
            if handler.is_configured() {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
            let number = request.word(0);
            let lpi = number >= u64::from(FIRST_LPI) && !self.irq.lpis.is_empty();
            let (lines, base) = if lpi {
                (&mut *self.irq.lpis, u64::from(self.irq.lpi_base))
            } else {
                (&mut *self.irq.lines, 0)
            };
            let count = lines.len() as u64;
            let index = number.wrapping_sub(base);
            if index >= count {
                return Err(InvocationError::range(base, base + count - 1));
            }
            let index = arch::word_to_usize(arch::mask_index_for_speculation(index, count));
            let line = lines.get_unchecked_mut(index);
            let reserved = !lpi
                && (index == usize::from(C::TIMER_INTID)
                    || (C::CPU_CAP.has_pmuv3 && index == usize::from(C::PMU_INTID))
                    || (index >= FIRST_SPI && !spi_is_routed(self.irq.routed_spis, index)));
            if reserved || !line.is_null() {
                return Err(InvocationError::new(ErrorCode::RevokeFirst));
            }
            *line = handler.state::<C>();
            (*request.extra[0]).cap =
                IrqHandlerCap::new_configured(handler.as_raw().physical_address(), number)
                    .into_raw();
        }
        Ok(())
    }

    pub(crate) unsafe fn invoke_irq_handler<C: KernelConfig>(
        &mut self,
        request: &Invocation,
        handler: &IrqHandlerCap,
    ) -> Result<()> {
        if !handler.is_configured() {
            return Err(InvocationError::new(ErrorCode::IllegalOperation));
        }
        let operation = IrqHandlerOp::try_from(request.label)
            .ok_or(InvocationError::new(ErrorCode::IllegalOperation))?;
        // SAFETY: The capability keeps the backing object alive. The internal notification slot has
        // a stable address throughout the object's lifetime.
        unsafe {
            let state = handler.state::<C>();
            let destination = &raw mut (*state).notification;
            match operation {
                IrqHandlerOp::SetNotification => {
                    request.require(0, 1)?;
                    let notification = request.cap(0);
                    if !notification.permits(CapabilityKind::Notification, CapRights::WRITE) {
                        return Err(InvocationError::argument(ErrorCode::InvalidCapability, 1));
                    }
                    let derived = *notification;
                    self.delete_slot::<C>(request.thread, destination)?;
                    Self::insert_cap(request.extra[0], destination, derived);
                },
                IrqHandlerOp::Clear => {
                    self.delete_slot::<C>(request.thread, destination)?;
                },
                IrqHandlerOp::Ack => self.ack_irq::<C>(handler),
            }
            Ok(())
        }
    }

    #[inline(always)]
    pub(crate) unsafe fn ack_irq<C: KernelConfig>(&mut self, handler: &IrqHandlerCap) {
        if handler.intid() >= FIRST_LPI {
            return;
        }
        // SAFETY: This core exclusively owns the IRQ state kept alive by the handler and the
        // corresponding GIC route.
        unsafe {
            let state = &mut *handler.state::<C>();
            match state.status {
                IrqStatus::Disabled => arch::irqchip_unmask::<C>(self.cpuid(), handler.intid()),
                IrqStatus::Enabled => return,
                IrqStatus::AwaitingAck(token) => {
                    // Clearing of interrupt sources on the device side
                    // must be completed before DIR.
                    moa_barrier::system_complete();
                    arch::irqchip_end::<C>(token);
                },
            }
            state.status = IrqStatus::Enabled;
        }
    }

    pub(crate) unsafe fn finalise_irq_handler<C: KernelConfig>(
        &mut self,
        current: *mut Tcb,
        handler: &IrqHandlerCap,
    ) -> Result<()> {
        let intid = handler.intid();
        // SAFETY: When deleting the last handler, this core has exclusive access to the ownership
        // table and the corresponding notification slot.
        unsafe {
            let state = &mut *handler.state::<C>();
            let lpi = intid >= FIRST_LPI;
            if !lpi && !matches!(state.status, IrqStatus::Disabled) {
                arch::irqchip_mask::<C>(self.cpuid(), intid);
                if let IrqStatus::AwaitingAck(token) = state.status {
                    arch::irqchip_end::<C>(token);
                }
                state.status = IrqStatus::Disabled;
            }
            self.delete_slot::<C>(current, &raw mut state.notification)?;
            if lpi {
                self.irq.lpis[(intid - self.irq.lpi_base) as usize] = ptr::null_mut();
            } else {
                self.irq.lines[intid as usize] = ptr::null_mut();
            }
        }
        Ok(())
    }
}
