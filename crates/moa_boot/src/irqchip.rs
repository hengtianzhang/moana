// SPDX-License-Identifier: Apache-2.0
//! The loader and kernel share the same interrupt numbers and controller physical layout.

use moa_sizes::Sizes;
use moa_uapi::{PhysAddr, PhysRange};

use crate::{MmioRanges, const_mmio_table};

/// The INTID of the first private peripheral interrupt (PPI). Smaller numbers belong to SGI.
pub const FIRST_PPI: usize = 16;

/// The first shared peripheral interrupt (SPI) INTID.
pub const FIRST_SPI: usize = 32;

/// The exclusive upper bound for regular INTID, with special numbering from 1020 to 1023.
pub const MAX_GIC_IRQS: u32 = 1020;

/// The INTID of the first physical LPI.
pub const FIRST_LPI: u32 = 8192;

/// The exclusive upper bound of the 24-bit hardware interrupt number space in `GICv3`.
pub const LPI_INTID_LIMIT: u32 = 1 << 24;

/// Physical register layout of the `GICv2` distributor and CPU interface.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GicV2Config {
    distributor: PhysAddr,
    cpu_interface: PhysAddr,
}

impl GicV2Config {
    /// `GICD_ITARGETSR` provides the CPU target bit for each SPI.
    pub const MAX_CPUS: usize = 8;

    /// Interrupt priorities have been enabled.
    pub const DEFAULT_PRIORITY: u8 = 0xa0;

    /// The suspended SGI remains in the controller until its default priority is restored.
    pub const MASKED_SGI_PRIORITY: u8 = u8::MAX;

    /// Construct configuration with a 4 KiB `GICD` and 8 KiB `GICC` window base address.
    pub const fn new(distributor: PhysAddr, cpu_interface: PhysAddr) -> Self {
        Self { distributor, cpu_interface }
    }

    /// Distributor physical base address.
    pub const fn distributor(&self) -> PhysAddr {
        self.distributor
    }

    /// CPU interface physical base address.
    pub const fn cpu_interface(&self) -> PhysAddr {
        self.cpu_interface
    }
}

const impl MmioRanges<Self> for GicV2Config {
    fn mmio_ranges(config: &Self) -> &[PhysRange] {
        const_mmio_table(&[&[
            PhysRange::from(config.distributor, u64::SZ_4K),
            PhysRange::from(config.cpu_interface, u64::SZ_8K),
        ]])
    }
}

/// Physical register layout of the `GICv3` distributor and redistributor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GicV3Config {
    distributor: PhysAddr,
    redistributors: &'static [PhysRange],
}

impl GicV3Config {
    const REDISTRIBUTOR_BYTES: u64 = u64::SZ_128K;

    /// Build the configuration from the distributor base address and redistributor ranges in
    /// logical CPU order.
    ///
    /// # Panics
    ///
    /// Triggers when the interval table is empty, the interval start is not aligned to 64 KiB, or
    /// the interval is less than 128 KiB.
    pub const fn new(distributor: PhysAddr, redistributors: &'static [PhysRange]) -> Self {
        assert!(!redistributors.is_empty(), "GICv3 requires at least one redistributor range");
        let mut remaining = redistributors;
        while let Some((range, rest)) = remaining.split_first() {
            let start = range.start.value();
            let end = range.end.value();
            assert!(
                moa_align::is_aligned(start, u64::SZ_64K)
                    && end >= start
                    && end - start >= Self::REDISTRIBUTOR_BYTES,
                "invalid GICv3 redistributor range"
            );
            remaining = rest;
        }
        Self { distributor, redistributors }
    }

    /// Construct `N` consecutive 128 KiB redistributor windows in physical address order.
    ///
    /// # Panics
    ///
    /// The exclusive end of a window exceeds the range of `u64`.
    pub const fn contiguous_redistributors<const N: usize>(mut base: PhysAddr) -> [PhysRange; N] {
        let mut ranges = [PhysRange::from(base, 0); N];
        let mut index = 0;
        while index < N {
            let range = PhysRange::from(base, Self::REDISTRIBUTOR_BYTES);
            base = range.end;
            ranges[index] = range;
            index += 1;
        }
        ranges
    }

    /// Distributor physical base address.
    pub const fn distributor(&self) -> PhysAddr {
        self.distributor
    }

    /// The redistributor's physical range, table index is the logical CPU number.
    pub const fn redistributors(&self) -> &'static [PhysRange] {
        self.redistributors
    }
}

const impl MmioRanges<Self> for GicV3Config {
    fn mmio_ranges(config: &Self) -> &[PhysRange] {
        const_mmio_table(&[
            &[PhysRange::from(config.distributor, u64::SZ_64K)],
            config.redistributors,
        ])
    }
}

/// Interrupt controller version and physical register layout for this board.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IrqchipConfig {
    /// The `GICv2` accesses CPU interfaces via MMIO.
    /// The `irqchip_data` stores a per-core byte-wide mask by logical core ID.
    GicV2(GicV2Config),
    /// The `GICv3` uses system registers to access the CPU interface.
    /// `irqchip_data` holds [`BootIts`](crate::BootIts) records.
    GicV3(GicV3Config),
}

impl IrqchipConfig {
    /// Return the GIC architecture version of the interrupt controller.
    pub const fn version(&self) -> u8 {
        match self {
            Self::GicV2(_) => 2,
            Self::GicV3(_) => 3,
        }
    }
}
