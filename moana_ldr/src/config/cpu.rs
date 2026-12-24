// SPDX-License-Identifier: Apache-2.0
//! Board-type CPU mapping and affinity query.

use moa_boot::{BootInfo, PT_ENTRIES};
use moa_uapi::PhysRange;

use super::irqchip::SpiConfig;
use super::loader::LoaderConfig;
use crate::cpus::MPIDR_AFFINITY_MASK;
use crate::mmap::count_pud_tables;

/// A boot-time core and its resource configuration.
#[derive(Clone, Copy, Debug)]
pub struct CpuMapEntry {
    mpidr_affinity: u64,
    core_group: usize,
    domain_count: u32,
    ttbr0_pages: u64,
    rams: &'static [PhysRange],
    devices: &'static [PhysRange],
    spis: &'static [SpiConfig],
}

impl CpuMapEntry {
    /// Configure a boot core and calculate the required PGD and PUD total page counts for its TTBR0
    /// based on private RAM.
    ///
    /// # Panics
    ///
    /// Triggers when the number of scheduling domains is zero or exceeds [`BootInfo::MAX_DOMAINS`].
    /// Triggers when any provided private RAM region is empty or exceeds the
    /// 48-bit low address space.
    pub const fn new(
        mpidr_affinity: u64,
        core_group: usize,
        domain_count: u32,
        rams: &'static [PhysRange],
        devices: &'static [PhysRange],
        spis: &'static [SpiConfig],
    ) -> Self {
        assert!(BootInfo::validate_domain_count(domain_count).is_ok());
        let ttbr0_pages = 1 + count_pud_tables(rams, 0, &mut [false; PT_ENTRIES]);
        Self { mpidr_affinity, core_group, domain_count, ttbr0_pages, rams, devices, spis }
    }

    /// The bits `Aff3` to `Aff0` in `MPIDR_EL1` remain in their register position, with each core's
    /// value being unique.
    pub const fn mpidr_affinity(&self) -> u64 {
        self.mpidr_affinity
    }

    /// The corresponding kernel configuration group.
    pub const fn core_group(&self) -> usize {
        self.core_group
    }

    /// The number of scheduling domains opened by this core.
    pub const fn domain_count(&self) -> u32 {
        self.domain_count
    }

    pub(crate) const fn ttbr0_pages(&self) -> u64 {
        self.ttbr0_pages
    }

    /// Private RAM assigned to this core, in one or more possibly disjoint regions.
    /// Each interval must be fully covered by [`LoaderConfig::LOADER_RAM`].
    pub const fn rams(&self) -> &'static [PhysRange] {
        self.rams
    }

    /// Device MMIO regions available to this core's kernel. The physical ranges can be disjoint.
    /// Whether devices are shared and how access is coordinated is defined and managed by the user.
    /// The device region must not overlap with [`LoaderConfig::LOADER_RAM`].
    /// The loader device is specified by [`LoaderConfig::SERIAL`] and
    /// [`moa_boot::BootConfig::IRQCHIP`].
    pub const fn devices(&self) -> &'static [PhysRange] {
        self.devices
    }

    /// SPI assigned to this core and its triggering mechanism.
    /// The loader writes these numbers to [`BootInfo::spi_intids`] of this core.
    pub const fn spis(&self) -> &'static [SpiConfig] {
        self.spis
    }
}

/// A read-only view of the board-type CPU mapping table, with table index
/// corresponding to logical CPU ID.
#[derive(Debug)]
pub(crate) struct CpuMap {
    entries: &'static [CpuMapEntry],
}

impl CpuMap {
    /// Construct a read-only mapping from the CPU entry in the board-type configuration.
    pub(crate) const fn new<C: LoaderConfig>() -> Self {
        Self { entries: C::CPU_MAP }
    }

    /// Lookup logical CPU ID based on hardware affinity.
    pub(crate) const fn cpuid(&self, affinity: u64) -> Option<usize> {
        let mut cpuid = 0;
        while cpuid < self.entries.len() {
            if self.entries[cpuid].mpidr_affinity() == affinity {
                return Some(cpuid);
            }
            cpuid += 1;
        }
        None
    }
}

pub(super) const fn validate<C: LoaderConfig>() {
    let cpus = CpuMap::new::<C>();
    assert!(!cpus.entries.is_empty(), "CPU_MAP must contain at least one CPU");
    let mut index = 0;
    while index < cpus.entries.len() {
        let affinity = cpus.entries[index].mpidr_affinity();
        assert!(affinity & !MPIDR_AFFINITY_MASK == 0, "CPU_MAP contains non-affinity MPIDR bits");
        assert!(
            matches!(cpus.cpuid(affinity), Some(first) if first == index),
            "duplicate MPIDR affinity in CPU_MAP"
        );
        index += 1;
    }
}
