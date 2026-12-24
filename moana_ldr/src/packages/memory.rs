//! Physical region allocation for the boot package.

use moa_uapi::PhysRange;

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
