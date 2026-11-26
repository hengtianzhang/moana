//! 根据加载器配置计算启动映射布局。

use core::{fmt, iter};

use moa_align::align_down;
use moa_boot::PhysRange;
use moa_sizes::Sizes;

use super::geometry::PGD_WINDOW_SIZE;
use super::{ENTRY_SIZE, PAGE_SIZE, PUD_BLOCK_SIZE};
use crate::config::LdrConfig;

/// 向外对齐到 1 GiB 后的物理地址包络。
#[derive(Clone, Copy, Debug)]
pub(crate) struct PhysBlocks {
    /// 第一个物理块的基址。
    pub(crate) first: u64,
    /// 最后一个物理块的基址，包含该块。
    pub(crate) last: u64,
}

impl PhysBlocks {
    const fn for_ranges(mut ranges: &[PhysRange], address_limit: u64) -> Option<Self> {
        if ranges.is_empty() {
            return None;
        }

        let mut start = u64::MAX;
        let mut end = 0;
        while let Some((range, remaining)) = ranges.split_first() {
            let range_start = range.start.value();
            let range_end = range.end.value();
            assert!(range_start < range_end, "invalid loader physical range");
            start = start.min(range_start);
            end = end.max(range_end);
            ranges = remaining;
        }
        assert!(
            address_limit >= PUD_BLOCK_SIZE && end <= address_limit,
            "loader physical range exceeds the address width of the boot descriptors"
        );

        Some(Self {
            first: align_down(start, PUD_BLOCK_SIZE),
            last: align_down(end - 1, PUD_BLOCK_SIZE),
        })
    }
}

/// 加载器在 48 位 `TTBR0` 虚拟地址空间内使用的启动映射布局。
#[derive(Clone, Copy, Debug)]
pub(crate) struct BootMappings {
    /// RAM 恒等映射的物理块包络。
    pub(crate) ram: PhysBlocks,
    /// 紧接 RAM 映射的 Device 物理块包络，无 MMIO 时为 `None`。
    pub(crate) device: Option<PhysBlocks>,
    /// 首个已用表项相对于 PGD 基址的字节偏移。
    pub(crate) first_pgd_offset: u64,
    /// 首个已用表项相对于第一张 PUD 基址的字节偏移。
    pub(crate) first_pud_offset: u64,
    /// RAM 和 Device 映射合计使用的 PUD 数。
    pub(crate) pud_count: u64,
    /// Device 虚拟地址与物理地址的环绕差，无 MMIO 时为零。
    pub(crate) device_offset: u64,
}

impl BootMappings {
    /// 根据板型的 RAM 和 MMIO 配置计算启动映射布局。
    ///
    /// # Panics
    /// 地址位宽或物理区间无效、RAM 为空、两个物理块包络重叠，或页表空间不足时触发。
    pub(crate) const fn for_loader<C: LdrConfig>() -> Self {
        assert!(C::VA_BITS == 48, "loader boot page tables require 48-bit VA");

        let address_limit = 1u64 << C::PA_BITS.min(C::VA_BITS);
        let ram =
            PhysBlocks::for_ranges(C::LOADER_RAM, address_limit).expect("loader RAM is empty");
        let first_pgd = ram.first / PGD_WINDOW_SIZE;
        assert!(
            ram.last / PGD_WINDOW_SIZE - first_pgd <= 1,
            "loader RAM identity map requires more than two PUD tables"
        );

        let device = PhysBlocks::for_ranges(C::LOADER_MMIO, address_limit);
        let (last_virtual_block, device_offset) = match &device {
            Some(device) => {
                assert!(
                    device.last < ram.first || ram.last < device.first,
                    "loader RAM and Device physical block envelopes overlap"
                );

                let device_virtual_first = ram.last + PUD_BLOCK_SIZE;
                let device_virtual_last = device_virtual_first + (device.last - device.first);
                (device_virtual_last, device_virtual_first.wrapping_sub(device.first))
            },
            None => (ram.last, 0),
        };
        assert!(
            last_virtual_block < 1u64 << C::VA_BITS,
            "loader Device mapping exceeds the TTBR0 address width"
        );

        let pud_count = last_virtual_block / PGD_WINDOW_SIZE - first_pgd + 1;
        assert!(pud_count <= 3, "loader RAM and Device require more than three PUD tables");
        let first_block_index = ram.first / PUD_BLOCK_SIZE;

        Self {
            ram,
            device,
            first_pgd_offset: first_pgd * ENTRY_SIZE,
            first_pud_offset: (first_block_index * ENTRY_SIZE) % PAGE_SIZE,
            pud_count,
            device_offset,
        }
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
