// SPDX-License-Identifier: Apache-2.0
//! Allocate boot memory from this core's private RAM.

use moa_uapi::{PhysAddr, PhysRange};

use super::error::{MemBlockError, Result};
use super::region::MemBlockType;

/// This core's startup memory allocator. Free memory is private RAM minus reserved regions.
#[derive(Debug)]
pub(crate) struct Memblock {
    memory: MemBlockType,
    reserved: MemBlockType,
    device: MemBlockType,
    share: MemBlockType,
    bottom_up: bool,
}

impl Memblock {
    /// Create an empty allocator, defaulting to allocation from low address.
    pub(crate) const fn new() -> Self {
        Self {
            memory: MemBlockType::new(),
            reserved: MemBlockType::new(),
            device: MemBlockType::new(),
            share: MemBlockType::new(),
            bottom_up: true,
        }
    }

    /// This core can be used for allocating private RAM.
    pub(crate) const fn memory(&self) -> &MemBlockType {
        &self.memory
    }

    /// Device MMIO range.
    pub(crate) const fn device(&self) -> &MemBlockType {
        &self.device
    }

    /// Shared RAM region.
    pub(crate) const fn share(&self) -> &MemBlockType {
        &self.share
    }

    /// Register allocatable private RAM.
    ///
    /// # Errors
    ///
    /// Returns an error if the interval is empty, overlaps with a device or shared RAM, or the
    /// interval table has insufficient capacity.
    #[moa_sec_macros::init]
    pub(crate) fn add_memory(&mut self, range: &PhysRange) -> Result<()> {
        if self.device.overlaps(range) || self.share.overlaps(range) {
            return Err(MemBlockError::InvalidRange);
        }
        self.memory.add_range(range)
    }

    /// Register device MMIO.
    ///
    /// # Errors
    ///
    /// Returns an error if the interval is empty, overlaps with private or shared RAM, or the
    /// interval table capacity is insufficient.
    #[moa_sec_macros::init]
    pub(crate) fn add_device(&mut self, range: &PhysRange) -> Result<()> {
        if self.memory.overlaps(range) || self.share.overlaps(range) {
            return Err(MemBlockError::InvalidRange);
        }
        self.device.add_range(range)
    }

    /// Register shared RAM.
    ///
    /// # Errors
    ///
    /// Returns an error if the interval is empty, overlaps with private RAM or devices, or the
    /// interval table capacity is insufficient.
    #[moa_sec_macros::init]
    pub(crate) fn add_share(&mut self, range: &PhysRange) -> Result<()> {
        if self.memory.overlaps(range) || self.device.overlaps(range) {
            return Err(MemBlockError::InvalidRange);
        }
        self.share.add_range(range)
    }

    /// Retain the physically occupied region to skip it during subsequent allocation.
    ///
    /// # Errors
    ///
    /// Returns an error if the interval is empty or if the reserved table capacity is insufficient.
    #[moa_sec_macros::init]
    pub(crate) fn reserve(&mut self, range: &PhysRange) -> Result<()> {
        self.reserved.add_range(range)
    }

    /// Undo retained records overlapping a given physical range may release only a portion of the
    /// original retained range.
    ///
    /// # Errors
    ///
    /// Return an error if the interval is empty, or if the retention table is full and a segment
    /// needs to be split into two.
    #[moa_sec_macros::init]
    pub(crate) fn free(&mut self, range: &PhysRange) -> Result<()> {
        self.reserved.remove_range(range)
    }

    /// Iterate over all byte ranges deliverable in private RAM in ascending
    /// order of physical address.
    #[moa_sec_macros::init]
    pub(crate) fn free_ranges(&self) -> impl DoubleEndedIterator<Item = PhysRange> {
        self.gaps().map(|(gap, _)| gap)
    }

    /// Allocate and retain `size` bytes from private RAM, returning the physically aligned starting
    /// address according to `align`.
    /// When the retention table is full, select an address in the allocation direction that can
    /// merge with an existing retained segment.
    ///
    /// # Errors
    ///
    /// Returns an error if the size is zero, alignment is not a non-zero power of two, contiguous
    /// free space is insufficient, or reserved table capacity is insufficient.
    #[moa_sec_macros::init]
    pub(crate) fn alloc(&mut self, size: u64, align: u64) -> Result<PhysAddr> {
        if size == 0 || !align.is_power_of_two() {
            return Err(MemBlockError::InvalidRange);
        }
        let addr = self.find_free(size, align)?;
        self.reserve(&PhysRange::from(addr, size))?;
        Ok(addr)
    }

    #[moa_sec_macros::init]
    fn find_free(&self, size: u64, align: u64) -> Result<PhysAddr> {
        let reserved = self.reserved.regions();
        let full = self.reserved.is_full();
        let mut error = MemBlockError::NoMemory;
        let mut gaps = self.gaps();
        while let Some((gap, i)) = if self.bottom_up { gaps.next() } else { gaps.next_back() } {
            let Some(limit) = gap.end.value().checked_sub(size) else { continue };
            let last = moa_align::align_down(limit, align);
            if last < gap.start.value() {
                continue;
            }
            let first = moa_align::align_up(gap.start.value(), align);
            let preferred = if self.bottom_up { first } else { last };
            if !full {
                return Ok(PhysAddr::from(preferred));
            }

            // When the table is full, only allocations that immediately follow a left-aligned
            // reserved segment or exactly end at a right-aligned reserved segment can be recorded.
            let joins_left = reserved[..i].last().is_some_and(|r| r.end.value() == first);
            let joins_right = reserved.get(i).is_some_and(|r| r.start.value() == last + size);
            let start = match (joins_left, joins_right) {
                (true, true) => preferred,
                (true, false) => first,
                (false, true) => last,
                (false, false) => {
                    error = MemBlockError::RegionsFull;
                    continue;
                },
            };
            return Ok(PhysAddr::from(start));
        }
        Err(error)
    }

    /// Return the index of each gap and the index of the rightmost retained segment. When there is
    /// no retained segment to the right, the index equals the total number of retained segments.
    #[moa_sec_macros::init]
    fn gaps(&self) -> impl DoubleEndedIterator<Item = (PhysRange, usize)> {
        let reserved = self.reserved.regions();
        self.memory.regions().iter().flat_map(move |ram| {
            let first = reserved.partition_point(|r| r.end <= ram.start);
            let next = reserved.partition_point(|r| r.start < ram.end);
            (first..=next).filter_map(move |i| {
                let start = if i == first { ram.start } else { reserved[i - 1].end };
                let end = if i == next { ram.end } else { reserved[i].start };
                (start < end).then_some((PhysRange { start, end }, i))
            })
        })
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use moa_sizes::Sizes;
    use moa_uapi::{PhysAddr, PhysRange};

    use self::std::vec::Vec;
    use super::{MemBlockError, MemBlockType, Memblock};

    #[test]
    fn allocates_from_low_memory_and_reserves_each_allocation() {
        let mut mb = Memblock::new();
        mb.add_device(&PhysRange::new(0, 16)).unwrap();
        mb.add_share(&PhysRange::new(16, 32)).unwrap();
        assert_eq!(mb.alloc(1, 1), Err(MemBlockError::NoMemory));
        mb.add_memory(&PhysRange::new(33, 96)).unwrap();
        mb.add_memory(&PhysRange::new(128, 160)).unwrap();
        mb.reserve(&PhysRange::new(60, 80)).unwrap();
        assert_eq!(mb.alloc(12, 16).unwrap().value(), 48);
        assert_eq!(mb.alloc(16, 16).unwrap().value(), 80);
        assert_eq!(mb.alloc(32, 16).unwrap().value(), 128);
        assert_eq!(mb.alloc(16, 1), Err(MemBlockError::NoMemory));
        assert_eq!(total_size(mb.memory()), 95);
        assert_eq!(total_size(&mb.reserved), 80);
        assert_eq!(total_size(mb.device()), 16);
        assert_eq!(total_size(mb.share()), 16);
    }

    #[test]
    fn handing_off_free_ram_skips_sparse_reservations() {
        let mut mb = Memblock::new();
        mb.add_memory(&PhysRange::new(0, 128)).unwrap();
        mb.add_share(&PhysRange::new(128, 160)).unwrap();
        mb.add_device(&PhysRange::new(160, 192)).unwrap();
        mb.add_memory(&PhysRange::new(192, 224)).unwrap();
        mb.reserve(&PhysRange::new(32, 64)).unwrap();
        mb.reserve(&PhysRange::new(80, 96)).unwrap();
        assert_eq!(mb.alloc(16, 16).unwrap().value(), 0);

        let free: Vec<_> = mb.free_ranges().map(|r| (r.start.value(), r.end.value())).collect();
        assert_eq!(free, [(16, 32), (64, 80), (96, 128), (192, 224)]);
        assert_eq!(total_size(&mb.reserved), 64);
    }

    #[test]
    fn releases_boot_pages_before_enumerating_free_ram() {
        let page = u64::SZ_4K;
        let mut mb = Memblock::new();
        mb.add_memory(&PhysRange::new(0, 10 * page)).unwrap();
        mb.add_memory(&PhysRange::new(12 * page, 14 * page)).unwrap();
        mb.reserve(&PhysRange::new(2 * page, 7 * page)).unwrap();
        assert_eq!(mb.alloc(2 * page, page), Ok(PhysAddr::from(0)));
        assert_eq!(mb.alloc(page, page), Ok(PhysAddr::from(7 * page)));

        let free: Vec<_> = mb.free_ranges().collect();
        assert_eq!(free, [
            PhysRange::new(8 * page, 10 * page),
            PhysRange::new(12 * page, 14 * page)
        ]);
        mb.free(&PhysRange::new(2 * page, 5 * page)).unwrap();
        let free: Vec<_> = mb.free_ranges().collect();
        assert_eq!(free, [
            PhysRange::new(2 * page, 5 * page),
            PhysRange::new(8 * page, 10 * page),
            PhysRange::new(12 * page, 14 * page),
        ]);
    }

    #[test]
    fn allocates_top_down_around_a_reservation_spanning_two_ram_ranges() {
        let mut mb = Memblock::new();
        mb.add_memory(&PhysRange::new(0, 32)).unwrap();
        mb.add_memory(&PhysRange::new(64, 96)).unwrap();
        mb.reserve(&PhysRange::new(12, 72)).unwrap();
        mb.bottom_up = false;
        assert_eq!(mb.alloc(12, 8).unwrap().value(), 80);
        assert_eq!(mb.alloc(10, 4).unwrap().value(), 0);
        mb.bottom_up = true;
        assert_eq!(mb.alloc(2, 2).unwrap().value(), 10);
        assert_eq!(mb.alloc(8, 8).unwrap().value(), 72);
        assert_eq!(mb.alloc(5, 1), Err(MemBlockError::NoMemory));
    }

    #[test]
    fn rejects_overlapping_memory_classes_in_either_registration_order() {
        let mut mb = Memblock::new();
        mb.add_share(&PhysRange::new(32, 64)).unwrap();
        mb.add_device(&PhysRange::new(64, 96)).unwrap();
        assert_eq!(mb.add_memory(&PhysRange::new(0, 33)), Err(MemBlockError::InvalidRange));
        assert_eq!(mb.add_memory(&PhysRange::new(95, 128)), Err(MemBlockError::InvalidRange));
        mb.add_memory(&PhysRange::new(0, 32)).unwrap();
        assert_eq!(mb.add_device(&PhysRange::new(0, 1)), Err(MemBlockError::InvalidRange));
        assert_eq!(mb.add_share(&PhysRange::new(31, 32)), Err(MemBlockError::InvalidRange));
        assert_eq!(mb.alloc(32, 1).unwrap().value(), 0);
        assert_eq!(mb.alloc(1, 1), Err(MemBlockError::NoMemory));
    }

    #[test]
    fn allocation_failure_preserves_reservations_at_capacity_and_at_the_address_limit() {
        let mut mb = Memblock::new();
        mb.add_memory(&PhysRange::new(u64::MAX - 7, u64::MAX)).unwrap();
        assert_eq!(mb.alloc(0, 1), Err(MemBlockError::InvalidRange));
        assert_eq!(mb.alloc(1, 3), Err(MemBlockError::InvalidRange));
        assert_eq!(mb.alloc(1, 16), Err(MemBlockError::NoMemory));
        assert_eq!(mb.alloc(u64::MAX, 1), Err(MemBlockError::NoMemory));
        for i in 0..32 {
            mb.reserve(&PhysRange::new(i * 2, i * 2 + 1)).unwrap();
        }
        assert_eq!(mb.alloc(7, 8), Err(MemBlockError::RegionsFull));
        assert_eq!(mb.reserved.cnt(), 32);
        assert_eq!(total_size(&mb.reserved), 32);
    }

    fn full_reservation_table() -> Memblock {
        let page = u64::SZ_4K;
        let mut mb = Memblock::new();
        mb.add_memory(&PhysRange::new(0, 128 * page)).unwrap();
        for i in (2..=64).step_by(2) {
            mb.reserve(&PhysRange::new(i * page, (i + 1) * page)).unwrap();
        }
        mb
    }

    #[test]
    fn full_table_allocates_the_lowest_mergeable_page() {
        let mut mb = full_reservation_table();
        let page = u64::SZ_4K;
        assert_eq!(mb.alloc(page, page), Ok(PhysAddr::from(page)));
        assert_eq!(mb.reserved.cnt(), 32);
        assert_eq!(total_size(&mb.reserved), 33 * page);
    }

    #[test]
    fn full_table_allocates_the_highest_mergeable_page() {
        let mut mb = full_reservation_table();
        let page = u64::SZ_4K;
        mb.bottom_up = false;
        assert_eq!(mb.alloc(page, page), Ok(PhysAddr::from(65 * page)));
        assert_eq!(mb.reserved.cnt(), 32);
        assert_eq!(total_size(&mb.reserved), 33 * page);
    }

    #[test]
    fn full_table_skips_unmergeable_gaps_and_can_join_at_a_ram_boundary() {
        for (bottom_up, expected) in [(true, 32), (false, 88)] {
            let mut mb = Memblock::new();
            mb.bottom_up = bottom_up;
            for (start, end) in [(0, 18), (32, 53), (64, 96), (112, 128)] {
                mb.add_memory(&PhysRange::new(start, end)).unwrap();
            }
            mb.reserve(&PhysRange::new(18, 32)).unwrap();
            mb.reserve(&PhysRange::new(96, 104)).unwrap();
            for i in 0..30 {
                let start = 200 + 2 * i;
                mb.reserve(&PhysRange::new(start, start + 1)).unwrap();
            }
            assert_eq!(mb.alloc(33, 8), Err(MemBlockError::NoMemory));
            assert_eq!(mb.alloc(8, 8), Ok(PhysAddr::from(expected)));
            assert_eq!(mb.reserved.cnt(), 32);
        }
    }

    fn total_size(table: &MemBlockType) -> u64 {
        table.regions().iter().map(|range| range.end.value() - range.start.value()).sum()
    }
}
