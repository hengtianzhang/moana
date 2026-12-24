// SPDX-License-Identifier: Apache-2.0
//! Static board type validation and this core startup entry point.

use moa_boot::{BootInfo, FIRST_PPI, FIRST_SPI, validate_boot_config, validate_counter_frequency};
use moa_time::counter_frequency;

use super::{cpu, irq, psci};
use crate::arch;
use crate::config::KernelConfig;
use crate::init::boot_panic;

/// Validate kernel static configuration when binding board type via `#[moana::runtime]`.
#[doc(hidden)]
pub const fn __validate<C: KernelConfig>() {
    if let Some(state) = C::SUSPEND.light.as_ref() {
        assert!(!state.quiesce_gic && !state.save_distributor);
    }
    validate_boot_config::<C>();
    let timer_intid = C::TIMER_INTID as usize;
    let pmu_intid = C::PMU_INTID as usize;
    assert!(
        timer_intid >= FIRST_PPI && timer_intid < FIRST_SPI,
        "TIMER_INTID must be a GIC PPI (16..=31)"
    );
    assert!(
        pmu_intid >= FIRST_PPI && pmu_intid < FIRST_SPI && pmu_intid != timer_intid,
        "PMU_INTID must be a GIC PPI distinct from the virtual timer"
    );
    let base = C::PHYS_BASE.value();
    let mut mmio = arch::irqchip_mmio_ranges::<C>();
    while let Some((range, remaining)) = mmio.split_first() {
        assert!(
            range.start.value() >= base && range.end.value() <= base + arch::DEVICE_WINDOW_SIZE,
            "GIC MMIO exceeds the kernel Device window"
        );
        mmio = remaining;
    }
}

/// Validate this core's hardware, firmware, and boot configuration in boot order. Report the status
/// on failure and halt the system.
///
/// # Safety
///
/// The boot block and SPI trailing table must conform to the loader handoff protocol.
#[moa_sec_macros::init]
pub(crate) unsafe fn check_kernel_config<C: KernelConfig>(bootinfo: &BootInfo) {
    if let Err(status) = validate_counter_frequency::<C>(counter_frequency()) {
        boot_panic(bootinfo, status);
    }
    if let Err(status) = psci::check::<C>() {
        boot_panic(bootinfo, status);
    }
    if let Err(status) = cpu::check::<C>() {
        boot_panic(bootinfo, status);
    }
    if let Err(status) = BootInfo::validate_domain_count(bootinfo.domain_count) {
        boot_panic(bootinfo, status);
    }
    // SAFETY: The caller guarantees the SPI trailing table is valid.
    if let Err(status) = unsafe { irq::check::<C>(bootinfo) } {
        boot_panic(bootinfo, status);
    }
}
