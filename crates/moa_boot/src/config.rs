// SPDX-License-Identifier: Apache-2.0
//! Configuration contract shared by the loader and kernel image.

use moa_cpucap::CpuCap;
use moa_sizes::Sizes;
use moa_uapi::PhysAddr;

use crate::{IrqchipConfig, KernelBootStatus, PUD_SIZE, PsciConduit, Result};

/// `moatargets` is a compile-time configuration provided to the startup image.
///
/// The kernel takes values per core group. For loaders across core groups, the address bit width,
/// cache line size, and stride are taken as the minimum over the executing core. The I-cache's PIPT
/// attribute and CPU capability are taken as the intersection with the executing core's values.
pub trait BootConfig {
    /// The board RAM and MMIO share a physical base address, which must be aligned to 1 GiB and not
    /// exceed the start of any used region.
    const PHYS_BASE: PhysAddr;

    /// Output the width of physical address bits.
    const PA_BITS: u8;

    /// The virtual address width for `TTBR0` and `TTBR1`.
    const VA_BITS: u8;

    /// The system counter frequency in Hz must match the non-zero 32-bit value of the current
    /// core's `CNTFRQ_EL0`.
    const COUNTER_FREQUENCY_HZ: u32;

    /// The platform-specified PSCI call channel. Firmware version must be at least 0.2.
    const PSCI_CONDUIT: PsciConduit;

    /// Additional DMA cache isolation alignment, in bytes; `0` indicates no additional alignment.
    /// Non-zero values must be 2's powers between 4 and 4096 bytes, and must cover cache line and
    /// write-back granularity on the device path.
    const DMA_CACHE_ALIGNMENT: usize;

    /// The `ASID` configuration bit width is set to 8 or 16, and must not exceed the width
    /// supported by any core within the group.
    const ASID_BITS: u8;

    /// The execution core's `CTR_EL0.IminLine` represents the minimum instruction
    /// cache line size in bytes.
    const ICACHE_LINE_BYTES: u32;

    /// Execute the minimum data cache line size specified by the core's `CTR_EL0.DminLine`.
    const DCACHE_LINE_BYTES: u32;

    /// The L1 instruction cache of this core uses physical indexing and physical tagging.
    const ICACHE_PIPT: bool;

    /// Maintains the instruction cache line size at virtual address, in bytes, must not exceed the
    /// minimum instruction cache line size of the execution core.
    const ICACHE_MAINTENANCE_STEP_BYTES: u32;

    /// Maintains a cache stride in terms of virtual address, measured in bytes, must not exceed the
    /// minimum data cache line size of the executing core.
    const DCACHE_MAINTENANCE_STEP_BYTES: u32;

    /// CPU capabilities enabled for this image.
    const CPU_CAP: CpuCap;

    /// Interrupt controller type and physical register layout shared across the board. `GICv3` must
    /// enable `CPU_CAP.has_gicv3`. The redistributor range is ordered by logical CPU number. When
    /// booting from EL2, `ID_AA64PFR0_EL1.GIC` must be non-zero.
    const IRQCHIP: IrqchipConfig;
}

/// Cache maintenance stride must be a power of 2 between 4 bytes and 128 KiB.
const fn valid_cache_step(bytes: u32) -> bool {
    bytes.is_power_of_two() && bytes >= u32::SZ_4 && bytes <= u32::SZ_128K
}

/// Validate the image's public configuration.
///
/// # Panics
///
/// Triggers when address translation, frequency, DMA alignment, cache line, or maintenance stride
/// exceeds supported ranges, or when the configured CPU capability is incompatible with the
/// selected interrupt controller.
pub const fn validate_boot_config<C: BootConfig>() {
    let _ = pa_range(C::PA_BITS);
    assert!(C::VA_BITS == 48, "boot page tables require 48-bit VA");
    let pa_bits = if C::PA_BITS < C::VA_BITS { C::PA_BITS } else { C::VA_BITS };
    assert!(
        C::PHYS_BASE.value() < 1 << pa_bits
            && moa_align::is_aligned(C::PHYS_BASE.value(), PUD_SIZE),
        "PHYS_BASE must be a 1 GiB aligned physical address"
    );
    assert!(C::COUNTER_FREQUENCY_HZ != 0, "COUNTER_FREQUENCY_HZ must be nonzero");
    assert!(
        C::DMA_CACHE_ALIGNMENT == 0
            || (C::DMA_CACHE_ALIGNMENT.is_power_of_two()
                && C::DMA_CACHE_ALIGNMENT >= usize::SZ_4
                && C::DMA_CACHE_ALIGNMENT <= usize::SZ_4K),
        "DMA_CACHE_ALIGNMENT must be zero or a power of two from 4 bytes to 4 KiB"
    );
    assert!(matches!(C::ASID_BITS, 8 | 16), "ASID_BITS must be 8 or 16");
    assert!(valid_cache_step(C::ICACHE_LINE_BYTES), "invalid I-cache line size");
    assert!(valid_cache_step(C::DCACHE_LINE_BYTES), "invalid D-cache line size");
    assert!(
        valid_cache_step(C::ICACHE_MAINTENANCE_STEP_BYTES)
            && C::ICACHE_MAINTENANCE_STEP_BYTES <= C::ICACHE_LINE_BYTES,
        "invalid I-cache maintenance step"
    );
    assert!(
        valid_cache_step(C::DCACHE_MAINTENANCE_STEP_BYTES)
            && C::DCACHE_MAINTENANCE_STEP_BYTES <= C::DCACHE_LINE_BYTES,
        "invalid D-cache maintenance step"
    );
    assert!(
        !matches!(C::IRQCHIP, IrqchipConfig::GicV3(_)) || C::CPU_CAP.has_gicv3,
        "GICv3 requires CPU_CAP.has_gicv3"
    );
}

/// Verify that the read hardware frequency matches the board type configuration.
///
/// # Errors
///
/// Returns [`KernelBootStatus::COUNTER_FREQUENCY_MISMATCH`] if hardware frequency and
/// configuration do not match.
#[inline]
pub const fn validate_counter_frequency<C: BootConfig>(actual: u32) -> Result<()> {
    if actual == C::COUNTER_FREQUENCY_HZ {
        Ok(())
    } else {
        Err(KernelBootStatus::COUNTER_FREQUENCY_MISMATCH)
    }
}

/// Encode the physical address bit width into `TCR_EL1.IPS`, with the start page
/// table using at most 48 bits.
///
/// # Panics
///
/// Triggered when bit width has no corresponding architecture encoding.
pub const fn pa_range(pa_bits: u8) -> u64 {
    match pa_bits {
        32 => 0,
        36 => 1,
        40 => 2,
        42 => 3,
        44 => 4,
        48 | 52 => 5,
        _ => panic!("unsupported output physical address width"),
    }
}
