// SPDX-License-Identifier: Apache-2.0
//! memblock 物理区间表。

use moa_uapi::{PhysAddr, PhysRange};

use super::error::{MemBlockError, Result};

const INIT_MEMBLOCK_REGIONS: usize = 32;

/// 按物理地址升序排列的区间表。
#[derive(Debug)]
pub(crate) struct MemBlockType {
    cnt: usize,
    total_size: u64,
    regions: [PhysRange; INIT_MEMBLOCK_REGIONS],
}

impl MemBlockType {
    /// 创建空区间表。
    pub(super) const fn new() -> Self {
        Self { cnt: 0, total_size: 0, regions: [PhysRange::new(0, 0); INIT_MEMBLOCK_REGIONS] }
    }

    /// 已登记的区间数。
    pub(crate) const fn cnt(&self) -> usize {
        self.cnt
    }

    pub(super) const fn is_full(&self) -> bool {
        self.cnt == self.regions.len()
    }

    /// 已登记的区间，按物理起始地址升序排列。
    pub(crate) const fn regions(&self) -> &[PhysRange] {
        self.regions.split_at(self.cnt).0
    }

    /// 二分查找包含物理地址的区间，返回它在 `regions()` 中的下标。
    pub(crate) const fn find(&self, addr: PhysAddr) -> Option<usize> {
        let addr = addr.value();
        let mut lo = 0;
        let mut hi = self.cnt;
        while lo < hi {
            let mid = usize::midpoint(lo, hi);
            let range = &self.regions[mid];
            if addr < range.start.value() {
                hi = mid;
            } else if addr >= range.end.value() {
                lo = mid + 1;
            } else {
                return Some(mid);
            }
        }
        None
    }

    /// 判断给定物理区间是否与已登记区间相交。空区间和仅端点相接的区间返回 `false`。
    pub(crate) fn overlaps(&self, range: &PhysRange) -> bool {
        if range.is_empty() {
            return false;
        }
        let regions = self.regions();
        let first = regions.partition_point(|r| r.end <= range.start);
        regions.get(first).is_some_and(|r| r.start < range.end)
    }

    /// 登记物理区间，合并相邻或重叠的区间，重叠字节只计一次。
    ///
    /// # Errors
    /// 区间为空或需要新增表项且表已满时返回错误。
    #[moa_sec_macros::init]
    pub(super) fn add_range(&mut self, range: &PhysRange) -> Result<()> {
        if range.is_empty() {
            return Err(MemBlockError::InvalidRange);
        }

        let regions = self.regions();
        let first = regions.partition_point(|r| r.end < range.start);
        let mut next = first;
        let mut range = *range;
        let mut merged_bytes = 0;
        for old in &regions[first..] {
            if old.start > range.end {
                break;
            }
            range.start = range.start.min(old.start);
            range.end = range.end.max(old.end);
            merged_bytes += old.end.value() - old.start.value();
            next += 1;
        }

        let merged = next - first;
        if merged == 0 && self.is_full() {
            return Err(MemBlockError::RegionsFull);
        }
        if merged != 1 {
            self.regions.copy_within(next..self.cnt, first + 1);
        }
        self.regions[first] = range;
        self.cnt = self.cnt - merged + 1;
        self.total_size += range.end.value() - range.start.value() - merged_bytes;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use moa_uapi::{PhysAddr, PhysRange};

    use super::{MemBlockError, MemBlockType};

    #[test]
    fn finds_the_region_containing_a_physical_address() {
        let mut table = MemBlockType::new();
        assert_eq!(table.find(PhysAddr::from(0)), None);
        table.add_range(&PhysRange::new(30, u64::MAX)).unwrap();
        table.add_range(&PhysRange::new(10, 20)).unwrap();
        for (addr, index) in [
            (9, None),
            (10, Some(0)),
            (19, Some(0)),
            (20, None),
            (29, None),
            (30, Some(1)),
            (u64::MAX - 1, Some(1)),
            (u64::MAX, None),
        ] {
            assert_eq!(table.find(PhysAddr::from(addr)), index);
        }
    }

    #[test]
    fn detects_nonempty_intersections_with_registered_ranges() {
        let mut table = MemBlockType::new();
        assert!(!table.overlaps(&PhysRange::new(0, u64::MAX)));
        table.add_range(&PhysRange::new(10, 20)).unwrap();
        table.add_range(&PhysRange::new(30, 40)).unwrap();
        for (start, end, expected) in [
            (0, 10, false),
            (20, 30, false),
            (40, u64::MAX, false),
            (15, 15, false),
            (18, 12, false),
            (12, 18, true),
            (19, 30, true),
            (20, 31, true),
            (0, u64::MAX, true),
        ] {
            assert_eq!(table.overlaps(&PhysRange::new(start, end)), expected, "[{start}, {end})");
        }
    }

    #[test]
    fn merges_adjacent_and_overlapping_ranges_in_address_order() {
        let mut table = MemBlockType::new();
        for (start, end) in [(40, 50), (10, 20), (30, 35), (15, 30), (35, 40), (12, 18)] {
            table.add_range(&PhysRange::new(start, end)).unwrap();
        }
        assert_eq!(table.cnt(), 1);
        assert_eq!(table.total_size, 40);
        let region = table.regions()[0];
        assert_eq!((region.start.value(), region.end.value()), (10, 50));
    }

    #[test]
    fn full_table_can_merge_but_cannot_insert_another_range() {
        let mut table = MemBlockType::new();
        for index in 0..32 {
            table.add_range(&PhysRange::new(2 * index, 2 * index + 1)).unwrap();
        }
        assert_eq!(table.add_range(&PhysRange::new(65, 66)), Err(MemBlockError::RegionsFull));
        assert_eq!(table.cnt(), 32);
        assert_eq!(table.total_size, 32);
        for (i, region) in table.regions().iter().enumerate() {
            let base = i as u64 * 2;
            assert_eq!((region.start.value(), region.end.value()), (base, base + 1));
        }
        table.add_range(&PhysRange::new(1, 2)).unwrap();
        assert_eq!(table.cnt(), 31);
        assert_eq!(table.total_size, 33);
        table.add_range(&PhysRange::new(65, 66)).unwrap();
        assert_eq!(table.cnt(), 32);
        assert_eq!(table.total_size, 34);
    }

    #[test]
    fn counts_only_new_bytes_at_the_address_limit() {
        let mut table = MemBlockType::new();
        table.add_range(&PhysRange::new(1, u64::MAX)).unwrap();
        table.add_range(&PhysRange::new(0, u64::MAX)).unwrap();
        assert_eq!(table.add_range(&PhysRange::new(1, 1)), Err(MemBlockError::InvalidRange));
        assert_eq!(table.add_range(&PhysRange::new(1, 0)), Err(MemBlockError::InvalidRange));
        assert_eq!(table.cnt(), 1);
        assert_eq!(table.total_size, u64::MAX);
    }
}
