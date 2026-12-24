// SPDX-License-Identifier: Apache-2.0
//! Collect the physical register ranges used by the loader driver.

use moa_boot::const_mmio_table;
use moa_uapi::PhysRange;

use super::{irqchip, serial};
use crate::config::{LoaderConfig, its_mmio};

/// Return all physical register ranges for the selected UART and interrupt controller.
pub(crate) const fn devices_ranges<C: LoaderConfig>() -> &'static [PhysRange] {
    const { const_mmio_table(&[gic_and_serial_ranges::<C>(), its_mmio::<C>()]) }
}

pub(crate) const fn gic_and_serial_ranges<C: LoaderConfig>() -> &'static [PhysRange] {
    const { const_mmio_table(&[serial::mmio_ranges::<C>(), irqchip::mmio_ranges::<C>()]) }
}
