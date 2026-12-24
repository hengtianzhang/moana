//! Initialize the interrupt controller according to board type.

use moa_boot::MmioRanges;
use moa_uapi::PhysRange;

use super::gicv2::{self, GicV2};
use super::gicv3::{self, GicV3};
use crate::config::{IrqchipConfig, LoaderConfig};

/// The loader invokes the interrupt controller driver in the order: global initialization, per-core
/// initialization, and SPI routing.
pub(super) trait Irqchip: const MmioRanges<Self::Config> {
    /// Board-level register configuration used by this driver.
    type Config;

    /// Initialize the shared distributor with SPIs disabled.
    ///
    /// # Safety
    ///
    /// The primary core must call this once with exclusive access and local IRQs masked, after
    /// device mappings and the serial port are ready. Configuration must match hardware. Firmware
    /// must allow access to the corresponding registers.
    unsafe fn init_global<C: LoaderConfig>(&self, config: &Self::Config) -> u32;

    /// Initialize the interrupt interface for the current core.
    ///
    /// # Safety
    ///
    /// Global initialization must be published, the current core must disable IRQs and exclusively
    /// own the local interface. Configuration must match the global initialization, and `cpuid`
    /// must be the logical ID of this core.
    unsafe fn init_cpu<C: LoaderConfig>(&self, config: &Self::Config, cpuid: usize);

    /// Set the target core and trigger mode for the board-level SPI, keeping interrupts disabled.
    ///
    /// # Safety
    ///
    /// The caller must observe every core's initialization result and exclusively own the
    /// distributor and driver boot data.
    unsafe fn init_spi_routes<C: LoaderConfig>(&self);

    /// Return the interrupt controller's private data for this core to pass to the kernel.
    fn init_boot_data<C: LoaderConfig>(&self) -> &[u8] {
        &[]
    }
}

/// Return physical ranges for the distributor and all local interfaces.
pub(crate) const fn mmio_ranges<C: LoaderConfig>() -> &'static [PhysRange] {
    const {
        match &C::IRQCHIP {
            IrqchipConfig::GicV2(config) => GicV2::mmio_ranges(config),
            IrqchipConfig::GicV3(config) => GicV3::mmio_ranges(config),
        }
    }
}

/// Initialize the distributor, leave SPIs disabled and return the number of implemented INTIDs.
///
/// # Safety
///
/// The primary core must initialize the serial port and device mappings first, then call this once
/// with exclusive access and local IRQs masked.
pub(crate) unsafe fn irqchip_init_global<C: LoaderConfig>() -> u32 {
    // SAFETY: The caller guarantees device mapping and exclusive access.
    unsafe {
        match &C::IRQCHIP {
            IrqchipConfig::GicV2(config) => gicv2::GIC.init_global::<C>(config),
            IrqchipConfig::GicV3(config) => gicv3::GIC.init_global::<C>(config),
        }
    }
}

/// Initialize the interrupt interface for this core.
///
/// # Safety
///
/// Global initialization must be published. IRQ must be disabled upon entry, and the parameter must
/// be the logical core ID of this core.
pub(crate) unsafe fn irqchip_init_cpu<C: LoaderConfig>(cpuid: usize) {
    // SAFETY: The caller guarantees global configuration is visible and that the current core has
    // exclusive access to the interrupt interface of this core.
    unsafe {
        match &C::IRQCHIP {
            IrqchipConfig::GicV2(config) => gicv2::GIC.init_cpu::<C>(config, cpuid),
            IrqchipConfig::GicV3(config) => gicv3::GIC.init_cpu::<C>(config, cpuid),
        }
    }
}

/// Write the SPI destination and trigger mode specified by the board type.
///
/// # Safety
///
/// All target cores must have published local initialization. The caller must exclusively own the
/// distributor throughout the call.
pub(crate) unsafe fn irqchip_init_spi_routes<C: LoaderConfig>() {
    // SAFETY: The caller guarantees that the device mapping is valid and local
    // initialization has been published.
    unsafe {
        match C::IRQCHIP {
            IrqchipConfig::GicV2(_) => gicv2::GIC.init_spi_routes::<C>(),
            IrqchipConfig::GicV3(_) => gicv3::GIC.init_spi_routes::<C>(),
        }
    }
}

/// Return the startup data of the interrupt controller.
pub(crate) fn irqchip_init_boot_data<C: LoaderConfig>() -> &'static [u8] {
    match C::IRQCHIP {
        IrqchipConfig::GicV2(_) => gicv2::GIC.init_boot_data::<C>(),
        IrqchipConfig::GicV3(_) => gicv3::GIC.init_boot_data::<C>(),
    }
}
