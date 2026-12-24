// SPDX-License-Identifier: Apache-2.0
//! Memory block physical address range table.

use moa_uapi::{PhysAddr, PhysRange};

use super::error::{MemBlockError, Result};

const INIT_MEMBLOCK_REGIONS: usize = 32;

/// A table of intervals ordered by physical address ascending.
#[derive(Debug)]
pub(crate) struct MemBlockType {
    cnt: usize,
    total_size: u64,
    regions: [PhysRange; INIT_MEMBLOCK_REGIONS],
}

impl MemBlockType {
    /// Create an empty interval table.
    pub(super) const fn new() -> Self {
        Self { cnt: 0, total_size: 0, regions: [PhysRange::new(0, 0); INIT_MEMBLOCK_REGIONS] }
    }

    /// Number of registered intervals.
    pub(crate) const fn cnt(&self) -> usize {
        self.cnt
    }

    pub(super) const fn is_full(&self) -> bool {
        self.cnt == self.regions.len()
    }

    /// Registered intervals, sorted by physical start address in ascending order.
    pub(crate) const fn regions(&self) -> &[PhysRange] {
        self.regions.split_at(self.cnt).0
    }

    /// Binary search for the interval containing a physical address, returning
    /// its index in `regions()`.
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

    /// Determine if a given physical interval overlaps with any registered interval. Return `false`
    /// for empty intervals and intervals that touch only at endpoints.
    #[moa_sec_macros::init]
    pub(crate) fn overlaps(&self, range: &PhysRange) -> bool {
        if range.is_empty() {
            return false;
        }
        let regions = self.regions();
        let first = regions.partition_point(|r| r.end <= range.start);
        regions.get(first).is_some_and(|r| r.start < range.end)
    }

    /// Register physical regions, merge adjacent or overlapping regions, counting
    /// overlapping bytes only once.
    ///
    /// # Errors
    ///
    /// Return an error when the interval is empty or a new table entry is
    /// needed and the table is full.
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

    /// Remove the portion overlapping with the given interval, retaining the remaining intervals on
    /// either side. Succeed directly if no intersection exists.
    ///
    /// # Errors
    ///
    /// Return an error if the interval is empty, or if the table is full and a split is needed to
    /// divide an interval into two parts.
    #[moa_sec_macros::init]
    pub(super) fn remove_range(&mut self, range: &PhysRange) -> Result<()> {
        if range.is_empty() {
            return Err(MemBlockError::InvalidRange);
        }

        let regions = self.regions();
        let first = regions.partition_point(|r| r.end <= range.start);
        let mut next = first;
        let mut removed_bytes = 0;
        for old in &regions[first..] {
            if old.start >= range.end {
                break;
            }
            let start = old.start.max(range.start);
            let end = old.end.min(range.end);
            removed_bytes += end.value() - start.value();
            next += 1;
        }
        if first == next {
            return Ok(());
        }

        let left = PhysRange { start: regions[first].start, end: range.start };
        let right = PhysRange { start: range.end, end: regions[next - 1].end };
        // Replace the hit entry with the remaining intervals from both sides, then append the
        // original table tail.
        let tail = first + usize::from(!left.is_empty()) + usize::from(!right.is_empty());
        let new_cnt = tail + (self.cnt - next);
        if new_cnt > self.regions.len() {
            return Err(MemBlockError::RegionsFull);
        }
        if tail != next {
            self.regions.copy_within(next..self.cnt, tail);
        }
        if !left.is_empty() {
            self.regions[first] = left;
        }
        if !right.is_empty() {
            self.regions[tail - 1] = right;
        }
        self.cnt = new_cnt;
        self.total_size -= removed_bytes;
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
    fn subtracts_a_range_and_preserves_surviving_reservations() {
        let mut table = MemBlockType::new();
        for (start, end) in [(10, 20), (30, 40), (50, 60)] {
            table.add_range(&PhysRange::new(start, end)).unwrap();
        }

        table.remove_range(&PhysRange::new(12, 16)).unwrap();
        assert_eq!(table.regions(), [
            PhysRange::new(10, 12),
            PhysRange::new(16, 20),
            PhysRange::new(30, 40),
            PhysRange::new(50, 60),
        ]);
        assert_eq!(table.total_size, 26);

        table.remove_range(&PhysRange::new(18, 55)).unwrap();
        assert_eq!(table.regions(), [
            PhysRange::new(10, 12),
            PhysRange::new(16, 18),
            PhysRange::new(55, 60),
        ]);
        assert_eq!(table.total_size, 9);
    }

    #[test]
    fn full_table_keeps_its_contents_if_removal_would_split_a_region() {
        let mut table = MemBlockType::new();
        for i in 0..32 {
            table.add_range(&PhysRange::new(8 * i, 8 * i + 4)).unwrap();
        }
        assert_eq!(table.remove_range(&PhysRange::new(1, 2)), Err(MemBlockError::RegionsFull));
        assert_eq!(table.cnt(), 32);
        assert_eq!(table.total_size, 128);
        for (i, range) in table.regions().iter().enumerate() {
            let base = i as u64 * 8;
            assert_eq!(*range, PhysRange::new(base, base + 4));
        }
        table.remove_range(&PhysRange::new(0, 1)).unwrap();
        assert_eq!(table.regions()[0], PhysRange::new(1, 4));
        assert_eq!(table.total_size, 127);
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
