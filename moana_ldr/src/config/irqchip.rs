// SPDX-License-Identifier: Apache-2.0
//! Interrupt controller configuration and board-level SPI routing.

use moa_boot::{FIRST_SPI, GicV2Config, IrqchipConfig, MAX_GIC_IRQS};

use super::loader::LoaderConfig;

/// SPI input trigger mode of the GIC.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IrqTrigger {
    /// Active-high.
    Level,
    /// Rising-edge triggered.
    Edge,
}

/// Shared peripheral interrupt (SPI) assigned to a core.
#[derive(Clone, Copy, Debug)]
pub struct SpiConfig {
    /// GIC's regular SPI INTID, ranging from 32 to 1019.
    pub intid: u16,
    /// Triggering modes of GIC inputs.
    pub trigger: IrqTrigger,
}

/// Iterate over SPI in order of CPU table and core internal configuration, carrying
/// the target logical core ID.
pub(crate) fn spi_routes<C: LoaderConfig>() -> impl Iterator<Item = (usize, &'static SpiConfig)> {
    C::CPU_MAP
        .iter()
        .enumerate()
        .flat_map(|(cpuid, cpu)| cpu.spis().iter().map(move |spi| (cpuid, spi)))
}

/// Validate interrupt controller configuration and SPI numbers across the entire CPU table.
pub(super) const fn validate<C: LoaderConfig>() {
    match &C::IRQCHIP {
        IrqchipConfig::GicV2(_) => {
            assert!(C::CPU_MAP.len() <= GicV2Config::MAX_CPUS, "GICv2 supports at most 8 CPUs");
        },
        IrqchipConfig::GicV3(config) => {
            assert!(
                config.redistributors().len() >= C::CPU_MAP.len(),
                "GICv3 redistributor table must cover every boot CPU"
            );
        },
    }

    let mut seen = [false; MAX_GIC_IRQS as usize];
    let mut cpus = C::CPU_MAP;
    while let Some((cpu, remaining_cpus)) = cpus.split_first() {
        let mut spis = cpu.spis();
        while let Some((spi, remaining_spis)) = spis.split_first() {
            let intid = spi.intid as usize;
            assert!(
                intid >= FIRST_SPI && intid < MAX_GIC_IRQS as usize,
                "SPI INTID must be 32..=1019"
            );
            assert!(!seen[intid], "duplicate SPI INTID in CPU_MAP");
            seen[intid] = true;
            spis = remaining_spis;
        }
        cpus = remaining_cpus;
    }
}
