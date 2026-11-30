// SPDX-License-Identifier: Apache-2.0
//! 加载器页表的编译期布局计算和校验。

use moa_align::{align_down, align_up, is_aligned};
use moa_boot::PhysRange;

use super::loader::LoaderConfig;
use crate::drivers;
use crate::mmap::{ENTRIES, PAGE_SIZE, PGD_WINDOW_SIZE, PUD_BLOCK_SIZE, contiguous_end};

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
            assert!(C::VA_BITS == 48, "loader boot page tables require 48-bit VA");
            let pa_bits = if C::PA_BITS < C::VA_BITS { C::PA_BITS } else { C::VA_BITS };
            let pa_limit = 1u64 << pa_bits;
            let ram = C::LOADER_RAM;
            let mmio = drivers::devices_ranges::<C>();
            assert!(!ram.is_empty(), "LOADER_RAM must contain RAM");
            let (_, ram_end) = checked_bounds(ram, pa_limit, &[]);
            let (device_start, device_end) = checked_bounds(mmio, pa_limit, ram);
            let device_start = align_down(device_start, PUD_BLOCK_SIZE);
            let virtual_start = align_up(ram_end, PUD_BLOCK_SIZE);
            let span = align_up(device_end, PUD_BLOCK_SIZE) - device_start;
            assert!(
                virtual_start + span <= 1u64 << C::VA_BITS,
                "loader Device mapping exceeds the TTBR0 address width"
            );
            let device_offset = virtual_start.wrapping_sub(device_start);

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
            let mut used = [false; ENTRIES];
            let count =
                count_slots(ram, 0, &mut used) + count_slots(mmio, device_offset, &mut used);
            assert!(
                allocation_start + count * PAGE_SIZE <= area.end.value(),
                "LOADER_ALLOC_RAM has too few pages for loader PUDs"
            );
            Self { mmio, device_offset, allocation_start, allocation_owner }
        }
    }
}

/// 校验各区间并返回整体边界。检查 MMIO 时排除板型 RAM。
const fn checked_bounds(
    mut ranges: &[PhysRange],
    limit: u64,
    excluded_ram: &[PhysRange],
) -> (u64, u64) {
    let mut first = u64::MAX;
    let mut end = 0;
    while let Some((range, remaining)) = ranges.split_first() {
        assert!(
            !range.is_empty() && range.end.value() <= limit,
            "invalid loader RAM or device physical range"
        );
        assert!(!overlaps_any(*range, excluded_ram), "device MMIO overlaps LOADER_RAM");
        if range.start.value() < first {
            first = range.start.value();
        }
        if range.end.value() > end {
            end = range.end.value();
        }
        ranges = remaining;
    }
    (first, end)
}

// 偏移按 1 GiB 对齐。范围端点和向外对齐后的块命中相同的 PGD 槽。
const fn count_slots(mut ranges: &[PhysRange], offset: u64, used: &mut [bool; ENTRIES]) -> u64 {
    let mut count = 0;
    while let Some((range, rest)) = ranges.split_first() {
        let first = range.start.value().wrapping_add(offset);
        let last = (range.end.value() - 1).wrapping_add(offset);
        let mut slot = (first / PGD_WINDOW_SIZE) as usize;
        let last_slot = (last / PGD_WINDOW_SIZE) as usize;
        while slot <= last_slot {
            if !used[slot] {
                used[slot] = true;
                count += 1;
            }
            slot += 1;
        }
        ranges = rest;
    }
    count
}

/// 校验 RAM 和设备区间的归属，返回页表分配区归属核的逻辑编号。
const fn validate_assignments<C: LoaderConfig>() -> usize {
    let board_ram = C::LOADER_RAM;
    let shared_ram = C::SHARED_RAM;
    validate_ram(shared_ram, board_ram);
    let area = C::LOADER_ALLOC_RAM;
    let mut owner = None;
    let mut cpuid = 0;
    while cpuid < C::CPU_MAP.len() {
        let cpu = &C::CPU_MAP[cpuid];
        assert!(!cpu.rams.is_empty(), "each CPU in CPU_MAP requires private RAM");
        validate_ram(cpu.rams, board_ram);
        let mut ranges = cpu.rams;
        while let Some((range, rest)) = ranges.split_first() {
            assert!(!overlaps_any(*range, shared_ram), "private and shared RAM ranges overlap");
            let mut previous = 0;
            while previous < cpuid {
                assert!(
                    !overlaps_any(*range, C::CPU_MAP[previous].rams),
                    "private RAM ranges of different CPUs overlap"
                );
                previous += 1;
            }
            ranges = rest;
        }
        checked_bounds(cpu.devices, 1u64 << C::PA_BITS, board_ram);
        if contiguous_end(cpu.rams, area.start).value() >= area.end.value() {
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
        assert!(!overlaps_any(*range, rest), "private or shared RAM ranges overlap");
        ranges = rest;
    }
}

const fn overlaps_any(range: PhysRange, mut others: &[PhysRange]) -> bool {
    while let Some((other, rest)) = others.split_first() {
        if range.start.value() < other.end.value() && other.start.value() < range.end.value() {
            return true;
        }
        others = rest;
    }
    false
}
