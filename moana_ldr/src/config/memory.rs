// SPDX-License-Identifier: Apache-2.0
//! Compile-time layout calculation and validation of the loader's page table.

use moa_align::{align_up, is_aligned};
use moa_boot::{PAGE_SIZE, PT_ENTRIES, PUD_SIZE};
use moa_uapi::PhysRange;

use super::loader::LoaderConfig;
use crate::drivers;
use crate::mmap::{contiguous_end, count_pud_tables};

/// Startup resource zone configuration.
#[derive(Debug)]
pub struct BootResourceRam {
    /// Aligned physical RAM regions must not overlap with private RAM,
    /// shared RAM, or device regions.
    pub ram: PhysRange,
    /// Logical core number for the remaining complete page.
    pub remaining_cpu: usize,
}

impl BootResourceRam {
    /// Boot resource area not configured for board type.
    pub const NONE: Self = Self { ram: PhysRange::new(0, 0), remaining_cpu: 0 };
}

#[derive(Debug)]
pub(crate) struct LoaderLayout {
    pub(crate) mmio: &'static [PhysRange],
    pub(crate) device_offset: u64,
    pub(crate) allocation_start: u64,
    pub(crate) allocation_owner: usize,
}

impl LoaderLayout {
    pub(crate) const fn new<C: LoaderConfig>() -> Self {
        const {
            let pa_bits = if C::PA_BITS < C::VA_BITS { C::PA_BITS } else { C::VA_BITS };
            let pa_limit = 1u64 << pa_bits;
            let physical_base = C::PHYS_BASE.value();
            let ram = C::LOADER_RAM;
            let mmio = drivers::devices_ranges::<C>();
            assert!(!ram.is_empty(), "LOADER_RAM must contain RAM");
            let ram_end = checked_end(ram, physical_base, pa_limit, &[]);
            let device_end = checked_end(mmio, physical_base, pa_limit, ram);
            let virtual_start = align_up(ram_end, PUD_SIZE);
            let span = align_up(device_end, PUD_SIZE) - physical_base;
            assert!(
                virtual_start + span <= 1u64 << C::VA_BITS,
                "loader Device mapping exceeds the TTBR0 address width"
            );
            let device_offset = virtual_start.wrapping_sub(physical_base);

            let area = C::LOADER_ALLOC_RAM;
            assert!(!area.is_empty(), "LOADER_ALLOC_RAM is empty");
            assert!(
                is_aligned(area.start.value(), PAGE_SIZE)
                    && is_aligned(area.end.value(), PAGE_SIZE),
                "LOADER_ALLOC_RAM must be page aligned"
            );
            let allocation_owner = validate_assignments::<C>();
            let allocation_start =
                if area.start.value() == 0 { PAGE_SIZE } else { area.start.value() };
            let mut used = [false; PT_ENTRIES];
            let count = count_pud_tables(ram, 0, &mut used)
                + count_pud_tables(mmio, device_offset, &mut used);
            assert!(
                allocation_start + count * PAGE_SIZE <= area.end.value(),
                "LOADER_ALLOC_RAM has too few pages for loader PUDs"
            );
            Self { mmio, device_offset, allocation_start, allocation_owner }
        }
    }
}

/// Validate each interval and return the highest physical endpoint. When checking
/// MMIO, exclude board-type RAM.
const fn checked_end(
    mut ranges: &[PhysRange],
    physical_base: u64,
    limit: u64,
    excluded_ram: &[PhysRange],
) -> u64 {
    let mut end = physical_base;
    while let Some((range, remaining)) = ranges.split_first() {
        assert!(
            !range.is_empty() && range.start.value() >= physical_base && range.end.value() <= limit,
            "invalid loader RAM or device physical range"
        );
        assert!(!overlaps_any(range, excluded_ram), "device MMIO overlaps LOADER_RAM");
        if range.end.value() > end {
            end = range.end.value();
        }
        ranges = remaining;
    }
    end
}

/// Validate RAM and device region ownership, return the logical index of the page table allocation
/// region owned by the core.
const fn validate_assignments<C: LoaderConfig>() -> usize {
    let board_ram = C::LOADER_RAM;
    let shared_ram = C::SHARED_RAM;
    validate_ram(shared_ram, board_ram);
    let config = &C::BOOT_RESOURCES;
    let resources = &config.ram;
    if resources.is_empty() {
        assert!(resources.start.value() == resources.end.value(), "inverted BOOT_RESOURCES RAM");
    } else {
        assert!(
            is_aligned(resources.start.value(), PAGE_SIZE)
                && is_aligned(resources.end.value(), PAGE_SIZE),
            "BOOT_RESOURCES RAM must be page aligned"
        );
        assert!(config.remaining_cpu < C::CPU_MAP.len(), "invalid BOOT_RESOURCES remaining_cpu");
        validate_ram(core::slice::from_ref(resources), board_ram);
        assert!(!overlaps_any(resources, shared_ram), "BOOT_RESOURCES RAM overlaps shared RAM");
    }
    let area = C::LOADER_ALLOC_RAM;
    let mut owner = None;
    let mut cpuid = 0;
    while cpuid < C::CPU_MAP.len() {
        let cpu = &C::CPU_MAP[cpuid];
        let rams = cpu.rams();
        assert!(!rams.is_empty(), "each CPU in CPU_MAP requires private RAM");
        validate_ram(rams, board_ram);
        assert!(
            resources.is_empty() || !overlaps_any(resources, rams),
            "BOOT_RESOURCES RAM overlaps private RAM"
        );
        let mut ranges = rams;
        while let Some((range, rest)) = ranges.split_first() {
            assert!(!overlaps_any(range, shared_ram), "private and shared RAM ranges overlap");
            let mut previous = 0;
            while previous < cpuid {
                assert!(
                    !overlaps_any(range, C::CPU_MAP[previous].rams()),
                    "private RAM ranges of different CPUs overlap"
                );
                previous += 1;
            }
            ranges = rest;
        }
        checked_end(cpu.devices(), C::PHYS_BASE.value(), 1u64 << C::PA_BITS, board_ram);
        if contiguous_end(rams, area.start).value() >= area.end.value() {
            owner = Some(cpuid);
        }
        cpuid += 1;
    }
    owner.expect("LOADER_ALLOC_RAM must be fully covered by one CPU's private RAM")
}

const fn validate_ram(mut ranges: &[PhysRange], board_ram: &[PhysRange]) {
    while let Some((range, rest)) = ranges.split_first() {
        assert!(!range.is_empty(), "empty private or shared RAM range");
        assert!(
            contiguous_end(board_ram, range.start).value() >= range.end.value(),
            "private or shared RAM range must be fully covered by LOADER_RAM"
        );
        assert!(!overlaps_any(range, rest), "private or shared RAM ranges overlap");
        ranges = rest;
    }
}

pub(super) const fn overlaps_any(range: &PhysRange, mut others: &[PhysRange]) -> bool {
    while let Some((other, rest)) = others.split_first() {
        if range.start.value() < other.end.value() && other.start.value() < range.end.value() {
            return true;
        }
        others = rest;
    }
    false
}
