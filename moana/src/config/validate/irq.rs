// SPDX-License-Identifier: Apache-2.0
//! Interrupt configuration verified at this core's startup.

use moa_align::is_aligned;
use moa_boot::{
    BootInfo, BootIts, FIRST_LPI, FIRST_SPI, GicV2Config, IrqchipConfig, ItsCommand,
    KernelBootStatus, LPI_INTID_LIMIT, MAX_GIC_IRQS, Result,
};
use moa_sizes::Sizes;

use crate::arch;
use crate::config::KernelConfig;

/// # Safety
///
/// The boot block and SPI trailing table must conform to the loader handoff protocol.
#[moa_sec_macros::init]
pub(super) unsafe fn check<C: KernelConfig>(bootinfo: &BootInfo) -> Result<()> {
    // SAFETY: The caller guarantees the SPI trailing table is valid.
    let spis = unsafe { bootinfo.spi_intids() };
    let count = bootinfo.irq_count as usize;
    let valid_count = (FIRST_SPI..MAX_GIC_IRQS as usize).contains(&count)
        && count.is_multiple_of(32)
        || count == MAX_GIC_IRQS as usize;
    let valid = valid_count
        && spis.iter().all(|&spi| (FIRST_SPI..count).contains(&usize::from(spi)))
        && match C::IRQCHIP {
            IrqchipConfig::GicV2(_) => {
                bootinfo.cpus.count as usize <= GicV2Config::MAX_CPUS
                    && bootinfo.irqchip_data.count == bootinfo.cpus.count
            },
            IrqchipConfig::GicV3(_) => valid_its::<C>(bootinfo),
        }
        && valid_lpis::<C>(bootinfo);
    valid.then_some(()).ok_or(KernelBootStatus::INVALID_IRQ_CONFIG)
}

#[moa_sec_macros::init]
fn valid_its<C: KernelConfig>(boot: &BootInfo) -> bool {
    let table = &boot.irqchip_data;
    if table.count == 0 {
        return boot.lpi_intids.count == 0;
    }
    if !table.count.is_multiple_of(BootIts::BYTES)
        || !(table.offset as usize).is_multiple_of(align_of::<BootIts>())
        || (table.offset as usize) < size_of::<BootInfo>()
        || table.offset.checked_add(table.count).is_none_or(|end| end > boot.byte_len)
    {
        return false;
    }
    // SAFETY: Start, length, and alignment match the handoff record layout.
    let instances = unsafe { boot.its() };
    let base = C::PHYS_BASE.value();
    let device_end = base + arch::DEVICE_WINDOW_SIZE;
    instances.iter().all(|its| {
        let mmio = its.base.value();
        is_aligned(mmio, u64::SZ_64K)
            && (base..=device_end - BootIts::MMIO_BYTES).contains(&mmio)
            && its.restore_bytes <= u64::from(u8::MAX) * ItsCommand::BYTES
            && its.restore_bytes.is_multiple_of(ItsCommand::BYTES)
    })
}

#[moa_sec_macros::init]
fn valid_lpis<C: KernelConfig>(boot: &BootInfo) -> bool {
    let lpis = &boot.lpi_intids;
    if lpis.count == 0 {
        return lpis.base == FIRST_LPI;
    }
    matches!(C::IRQCHIP, IrqchipConfig::GicV3(_))
        && lpis.base >= FIRST_LPI
        && lpis.base.checked_add(lpis.count).is_some_and(|end| end <= LPI_INTID_LIMIT)
}
