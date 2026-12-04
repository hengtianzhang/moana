//! 启动包的物理区间分配。

use moa_align::align_up;
use moa_uapi::PhysRange;

use crate::config::LoaderConfig;
use crate::mmap::contiguous_end;

pub(super) fn available<'a>(
    ranges: &'a [PhysRange],
    mapped: &'a [PhysRange],
    loader: &'a PhysRange,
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

pub(super) fn app_range<C: LoaderConfig>(len: u64, loader: &PhysRange, page: u64) -> PhysRange {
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
