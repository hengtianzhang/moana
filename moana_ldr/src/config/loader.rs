// SPDX-License-Identifier: Apache-2.0
//! Board configuration and validation for the loader.

use moa_boot::{BootConfig, validate_boot_config};
use moa_uapi::PhysRange;

use super::cpu::{self, CpuMapEntry};
use super::irqchip;
use super::its::{self, ItsConfig};
use super::memory::{BootResourceRam, LoaderLayout};
use super::serial::SerialConfig;

/// Static configuration implemented by the loader binary program.
///
/// The loader derives device register ranges from [`Self::SERIAL`] and [`BootConfig::IRQCHIP`].
/// These ranges must not overlap [`Self::LOADER_RAM`]. The device window uses
/// [`BootConfig::PHYS_BASE`] and maps registers with Device attributes after the identity mapping
/// of RAM. A 1 GiB block may cover gaps at range boundaries. Access devices through their Device
/// virtual addresses.
pub trait LoaderConfig: BootConfig {
    /// Board type name used for boot logs, specified by the loader binary.
    const BOARDNAME: &'static str;

    /// One entry per booted core, including the primary core. Each index is a logical CPU ID.
    /// On `GICv3`, indices must match the redistributors in [`BootConfig::IRQCHIP`].
    /// Each configuration specifies the number of scheduling domains for the core and the SPI
    /// assigned to it.
    /// The private RAM region for each core must not overlap.
    /// Each SPI `INTID` appears at most once throughout the table.
    /// The loader's entire runtime range must lie in the primary core's private RAM. See
    /// [`moa_boot`] for handoff ordering.
    const CPU_MAP: &'static [CpuMapEntry];

    /// Physical RAM shared by the kernels on all boot cores. The regions can be disjoint. Each
    /// region must be completely covered by [`Self::LOADER_RAM`], and must not
    /// overlap with private RAM.
    const SHARED_RAM: &'static [PhysRange];

    /// All physical RAM provided by the board, possibly in disjoint regions.
    /// Must cover the private RAM of each core, [`Self::SHARED_RAM`], and [`BootResourceRam::ram`].
    /// The loader establishes an identity mapping with Normal memory attributes.
    const LOADER_RAM: &'static [PhysRange];

    /// Physical RAM for loader page tables. Prefer low addresses in the primary core's private RAM.
    /// The range must be page-aligned, within the primary core's private RAM and
    /// disjoint from the loader image.
    const LOADER_ALLOC_RAM: PhysRange;

    /// Resident startup resource area.
    const BOOT_RESOURCES: BootResourceRam = BootResourceRam::NONE;

    /// Early UART hardware configuration.
    /// The primary core initializes the serial port after [`Self::early_init`] returns. Power,
    /// clocks and pins must be ready by then.
    const SERIAL: SerialConfig;

    /// ITS topology and static MSI routing.
    /// Hardware tables are allocated from [`Self::BOOT_RESOURCES`].
    const ITS: ItsConfig = ItsConfig::NONE;

    /// Runs once on the primary core after mapping the serial port and interrupt controller MMIO
    /// but before initializing those devices.
    /// On entry, the local IRQ is masked. The hook must maintain this mask during execution.
    fn early_init() {}

    /// Runs once on the primary core after all secondary cores come online, SPI routes are
    /// configured and local exceptions are unmasked.
    /// This hook may run concurrently with [`Self::secondary_init`] on secondary cores.
    fn late_init() {}

    /// Runs once on each secondary core after it initializes its local interrupt interface, unmasks
    /// exceptions and publishes its online status. Multiple secondary cores can run this hook
    /// concurrently while the primary core configures SPI routing.
    fn secondary_init() {}
}

/// Verified static configuration by `runtime_ldr` during board type binding.
#[doc(hidden)]
pub const fn __validate<C: LoaderConfig>() {
    validate_boot_config::<C>();
    cpu::validate::<C>();
    irqchip::validate::<C>();
    its::validate::<C>();
    let _ = LoaderLayout::new::<C>();
}
