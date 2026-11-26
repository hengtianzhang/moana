//! 计算和输出加载器使用的物理区间。

use core::{fmt, iter};

use moa_boot::PhysRange;
use moa_sizes::Sizes;
use moa_uapi::PhysAddr;

/// 从起点开始，返回一组物理区间可连续覆盖的最远地址。
pub(crate) const fn contiguous_end(ranges: &[PhysRange], start: PhysAddr) -> PhysAddr {
    let mut end = start.value();
    loop {
        let mut remaining = ranges;
        let mut next = end;
        while let Some((ram, rest)) = remaining.split_first() {
            if ram.start.value() <= end && ram.end.value() > next {
                next = ram.end.value();
            }
            remaining = rest;
        }
        if next == end {
            return PhysAddr::from(end);
        }
        end = next;
    }
}

/// 输出启动布局中的左闭右开物理区间和大小。
pub(crate) fn phys_ranges(label: &str, ranges: impl IntoIterator<Item = PhysRange>) {
    const LABEL_WIDTH: usize = 18;

    let mut ranges = ranges.into_iter().peekable();
    let Some(first) = ranges.next() else {
        println!("  {label:<LABEL_WIDTH$} (none)");
        return;
    };
    let padding = LABEL_WIDTH.saturating_sub(label.chars().count());
    if ranges.peek().is_none() {
        print_phys_range(format_args!("{label}"), padding, first);
        return;
    }

    for (index, range) in iter::once(first).chain(ranges).enumerate() {
        let digits = index.checked_ilog10().unwrap_or(0) as usize + 1;
        let padding = padding.saturating_sub(digits + 1);
        print_phys_range(format_args!("{label} {index}"), padding, range);
    }
}

fn print_phys_range(label: fmt::Arguments<'_>, padding: usize, range: PhysRange) {
    let start = range.start.value();
    let end = range.end.value();
    let size = end.saturating_sub(start);
    let (scale, unit) = [(u64::SZ_1G, "GiB"), (u64::SZ_1M, "MiB"), (u64::SZ_1K, "KiB")]
        .into_iter()
        .find(|&(scale, _)| size >= scale)
        .unwrap_or((1, "B"));
    let thousandths = ((size % scale) * 1_000 + scale / 2) / scale;
    let whole = size / scale + thousandths / 1_000;
    let fraction = thousandths % 1_000;
    if fraction == 0 {
        println!("  {label}{:padding$} [{start:#018x}, {end:#018x}) {whole} {unit}", "");
    } else {
        println!(
            "  {label}{:padding$} [{start:#018x}, {end:#018x}) {whole}.{fraction:03} {unit}",
            ""
        );
    }
}
