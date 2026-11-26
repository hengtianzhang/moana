//! 启动时使用的物理区间校验和分配。

use moa_align::align_up;
use moa_boot::PhysRange;
use moa_uapi::PhysAddr;

use crate::config::LdrConfig;

pub(super) fn validate<C: LdrConfig>(primary: usize, loader: PhysRange) {
    let limit = PhysAddr::from(1 << C::PA_BITS.min(48));
    assert!(!loader.is_empty(), "empty loader image");
    let ranges = C::CPU_MAP.iter().flat_map(|cpu| cpu.ram).chain(C::SHARED_RAM);
    for (index, ram) in ranges.clone().enumerate() {
        assert!(!ram.is_empty() && ram.end <= limit, "invalid private or shared RAM range");
        assert!(
            contiguous_end(C::LOADER_RAM, ram.start) >= ram.end,
            "private or shared RAM range must be fully covered by LOADER_RAM"
        );
        assert!(
            !ranges.clone().take(index).any(|other| ram.start < other.end && other.start < ram.end),
            "private or shared RAM ranges overlap"
        );
    }
    assert!(
        contiguous_end(C::CPU_MAP[primary].ram, loader.start) >= loader.end,
        "loader image must be in boot CPU private RAM"
    );
    for device in C::CPU_MAP.iter().flat_map(|cpu| cpu.devices).filter(|range| !range.is_empty()) {
        assert!(
            !C::LOADER_RAM.iter().any(|ram| device.start < ram.end && ram.start < device.end),
            "kernel device MMIO overlaps LOADER_RAM"
        );
    }
}

pub(super) fn available<'a>(
    ranges: &'a [PhysRange],
    mapped: &'a [PhysRange],
    loader: PhysRange,
) -> impl Iterator<Item = PhysRange> + 'a {
    mapped_ranges(ranges, mapped)
        .flat_map(move |range| {
            [PhysRange { start: range.start, end: range.end.min(loader.start) }, PhysRange {
                start: range.start.max(loader.end),
                end: range.end,
            }]
        })
        .filter(|range| !range.is_empty())
}

pub(super) fn mapped_ranges<'a>(
    ranges: &'a [PhysRange],
    mapped: &'a [PhysRange],
) -> impl Iterator<Item = PhysRange> + 'a {
    ranges.iter().flat_map(move |ram| {
        let start = ram.start;
        let end = contiguous_end(ranges, start);
        mapped.iter().filter_map(move |initial| {
            let start = start.max(initial.start);
            let end = end.min(contiguous_end(mapped, start));
            (start < end).then_some(PhysRange { start, end })
        })
    })
}

fn contiguous_end(ranges: &[PhysRange], start: PhysAddr) -> PhysAddr {
    let mut end = start;
    loop {
        let next = ranges
            .iter()
            .fold(end, |limit, ram| if ram.start <= end { limit.max(ram.end) } else { limit });
        if next == end {
            return end;
        }
        end = next;
    }
}

pub(super) fn app_range<C: LdrConfig>(len: u64, loader: PhysRange, page: u64) -> PhysRange {
    if len == 0 {
        return PhysRange::new(0, 0);
    }
    available(C::SHARED_RAM, C::LOADER_RAM, loader)
        .find_map(|free| {
            let start = align_up(free.start.value().max(page), page);
            let end = start.checked_add(len)?;
            (end <= free.end.value()).then_some(PhysRange::new(start, end))
        })
        .expect("no shared RAM for app.pkg")
}
