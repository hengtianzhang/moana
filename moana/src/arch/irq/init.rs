// SPDX-License-Identifier: Apache-2.0
//! Interrupt controller mappings and IPI topologies used at boot time.

use moa_boot::{BootCpu, GicV2Config, GicV3Config, IrqchipConfig, MmioRanges};
use moa_uapi::PhysRange;

use super::gicv3::{GicV3, SgiTarget};
use crate::config::KernelConfig;

pub(crate) const fn irqchip_mmio_ranges<C: KernelConfig>() -> &'static [PhysRange] {
    const {
        match &C::IRQCHIP {
            IrqchipConfig::GicV2(config) => GicV2Config::mmio_ranges(config),
            IrqchipConfig::GicV3(config) => GicV3Config::mmio_ranges(config),
        }
    }
}

#[moa_sec_macros::init]
pub(crate) fn irqchip_init_ipi<C: KernelConfig>(
    cpus: &[BootCpu],
    sgi_targets: &mut [SgiTarget],
) -> usize {
    match &C::IRQCHIP {
        IrqchipConfig::GicV2(_) => 1,
        IrqchipConfig::GicV3(_) => GicV3::<C>::init_ipi(cpus, sgi_targets),
    }
}
