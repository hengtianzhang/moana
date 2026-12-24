// SPDX-License-Identifier: Apache-2.0
//! Static dispatch for interrupt controller interfaces and runtime operations.

use moa_boot::{FIRST_LPI, FIRST_PPI, IrqchipConfig, MAX_GIC_IRQS};
use moa_time::Tick;
use moa_uapi::IpiNumber;

use super::common::wait_timeout;
use super::gicv2::GicV2;
use super::gicv3::{GicV3, SgiTarget};
use crate::config::KernelConfig;
use crate::object::{IrqState, IrqStatus};

/// Distributes tokens using INTID, EOIR, and DIR, returning the original token via the
/// acknowledgment register.
#[derive(Clone, Copy, Debug)]
pub(crate) struct IrqAck {
    pub(crate) intid: u32,
    pub(crate) token: u32,
}

pub(super) trait Irqchip {
    type Config;
    type IpiTarget: 'static;

    const MASKS_SGI_BY_PRIORITY: bool = false;

    /// Read the acknowledgment register to obtain the currently highest-priority pending interrupt.
    unsafe fn acknowledge(config: &Self::Config) -> IrqAck;

    /// Write EOIR to release runtime priority. Interrupts with active state retain that state.
    unsafe fn handoff(config: &Self::Config, ack: IrqAck);

    /// Write DIR to fully end this interrupt. The caller must first complete the device-side write.
    unsafe fn end(config: &Self::Config, token: u32);

    /// Read the INTID of the pending interrupt. Special value indicates no
    /// interrupt to acknowledge.
    unsafe fn pending(config: &Self::Config) -> u32;

    /// Mask a specified interrupt and wait for it to take effect, preserving the pending state.
    unsafe fn mask(config: &Self::Config, cpuid: usize, intid: u32, timeout: Tick);

    /// Enable the specified interrupt to allow delivered interrupts that were previously suspended.
    unsafe fn unmask(config: &Self::Config, cpuid: usize, intid: u32);

    /// Encode the target according to controller format, return the number of operands written.
    /// `operands` must be zeroed and capable of holding all target groups of the topology.
    fn encode_ipi<'a>(
        number: IpiNumber,
        targets: impl Iterator<Item = &'a Self::IpiTarget>,
        operands: &mut [u64],
    ) -> usize;

    /// Send operand encoded by this controller.
    unsafe fn send_ipi(config: &Self::Config, operands: &[u64], local_only: bool);
}

#[inline(always)]
pub(crate) unsafe fn irqchip_acknowledge<C: KernelConfig>() -> IrqAck {
    // SAFETY: IRQ entry exclusive access register for this core.
    unsafe {
        match &C::IRQCHIP {
            IrqchipConfig::GicV2(config) => GicV2::<C>::acknowledge(config),
            IrqchipConfig::GicV3(config) => GicV3::<C>::acknowledge(config),
        }
    }
}

#[inline(always)]
pub(crate) unsafe fn irqchip_handoff<C: KernelConfig>(ack: IrqAck) {
    // SAFETY: Ack comes from the confirmation operation of this IRQ entry.
    unsafe {
        match &C::IRQCHIP {
            IrqchipConfig::GicV2(config) => GicV2::<C>::handoff(config, ack),
            IrqchipConfig::GicV3(config) => GicV3::<C>::handoff(config, ack),
        }
    }
}

#[inline(always)]
pub(crate) unsafe fn irqchip_end<C: KernelConfig>(token: u32) {
    // SAFETY: This core has lowered the priority of this IRQ, the IRQ remains in active state.
    unsafe {
        match &C::IRQCHIP {
            IrqchipConfig::GicV2(config) => GicV2::<C>::end(config, token),
            IrqchipConfig::GicV3(config) => GicV3::<C>::end(config, token),
        }
    }
}

#[inline(always)]
pub(crate) unsafe fn irqchip_pending<C: KernelConfig>(lines: &[*mut IrqState]) -> bool {
    // SAFETY: The caller guarantees that the IRQ table is passed to this core and the interrupt
    // interface has been initialized.
    unsafe {
        match &C::IRQCHIP {
            IrqchipConfig::GicV2(config) => pending_with::<GicV2<C>>(config, lines),
            IrqchipConfig::GicV3(config) => pending_with::<GicV3<C>>(config, lines),
        }
    }
}

#[inline(always)]
pub(super) unsafe fn pending_with<I: Irqchip>(config: &I::Config, lines: &[*mut IrqState]) -> bool {
    // SAFETY: The interrupt interface of this core is initialized, and the SGI entry is kept alive
    // during query by this core.
    unsafe {
        let intid = I::pending(config);
        // Use SGI-based handler state filtering with priority masking synchronization.
        if I::MASKS_SGI_BY_PRIORITY && (intid as usize) < FIRST_PPI {
            return lines[intid as usize]
                .as_ref()
                .is_some_and(|state| matches!(state.status, IrqStatus::Enabled));
        }
        !(MAX_GIC_IRQS..FIRST_LPI).contains(&intid)
    }
}

#[inline(always)]
pub(crate) unsafe fn irqchip_mask<C: KernelConfig>(cpuid: usize, intid: u32) {
    let timeout = const { wait_timeout::<C>() };
    // SAFETY: The caller verified the ownership of INTID and confirms mask
    // is effective before return.
    unsafe {
        match &C::IRQCHIP {
            IrqchipConfig::GicV2(config) => GicV2::<C>::mask(config, cpuid, intid, timeout),
            IrqchipConfig::GicV3(config) => GicV3::<C>::mask(config, cpuid, intid, timeout),
        }
    }
}

#[inline(always)]
pub(crate) unsafe fn irqchip_unmask<C: KernelConfig>(cpuid: usize, intid: u32) {
    // SAFETY: Caller provides this core number and has verified INTID ownership.
    unsafe {
        match &C::IRQCHIP {
            IrqchipConfig::GicV2(config) => GicV2::<C>::unmask(config, cpuid, intid),
            IrqchipConfig::GicV3(config) => GicV3::<C>::unmask(config, cpuid, intid),
        }
    }
}

pub(crate) fn irqchip_encode_ipi<C: KernelConfig>(
    number: IpiNumber,
    selected: impl Iterator<Item = usize>,
    irqchip_data: &[u8],
    sgi_targets: &[SgiTarget],
    operands: &mut [u64],
) -> usize {
    match &C::IRQCHIP {
        IrqchipConfig::GicV2(_) => {
            GicV2::<C>::encode_ipi(number, selected.map(|cpu| &irqchip_data[cpu]), operands)
        },
        IrqchipConfig::GicV3(_) => {
            GicV3::<C>::encode_ipi(number, selected.map(|cpu| &sgi_targets[cpu]), operands)
        },
    }
}

/// # Safety
///
/// The operand slice must be non-empty and encoded according to the `C` controller. `GICv2` accepts
/// only one operand.
/// `local_only` can only be true when the target contains only this core.
#[inline(always)]
pub(crate) unsafe fn irqchip_send_ipi<C: KernelConfig>(operands: &[u64], local_only: bool) {
    // SAFETY: The caller holds an SGI operand encoded and validated by this controller.
    unsafe {
        match &C::IRQCHIP {
            IrqchipConfig::GicV2(config) => GicV2::<C>::send_ipi(config, operands, local_only),
            IrqchipConfig::GicV3(config) => GicV3::<C>::send_ipi(config, operands, local_only),
        }
    }
}
