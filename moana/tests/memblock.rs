// SPDX-License-Identifier: Apache-2.0
//! 启动物理内存的区间管理和分配。

use moa_sizes::Sizes;
use moa_uapi::{PhysAddr, PhysRange};
use moana::memblock::{MemBlockError, MemBlockType, Memblock};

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
    assert_eq!(table.total_size(), 40);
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
    assert_eq!(table.total_size(), 32);
    for (i, region) in table.regions().iter().enumerate() {
        let base = i as u64 * 2;
        assert_eq!((region.start.value(), region.end.value()), (base, base + 1));
    }
    table.add_range(&PhysRange::new(1, 2)).unwrap();
    assert_eq!(table.cnt(), 31);
    assert_eq!(table.total_size(), 33);
    table.add_range(&PhysRange::new(65, 66)).unwrap();
    assert_eq!(table.cnt(), 32);
    assert_eq!(table.total_size(), 34);
}

#[test]
fn counts_only_new_bytes_at_the_address_limit() {
    let mut table = MemBlockType::new();
    table.add_range(&PhysRange::new(1, u64::MAX)).unwrap();
    table.add_range(&PhysRange::new(0, u64::MAX)).unwrap();
    assert_eq!(table.add_range(&PhysRange::new(1, 1)), Err(MemBlockError::InvalidRange));
    assert_eq!(table.add_range(&PhysRange::new(1, 0)), Err(MemBlockError::InvalidRange));
    assert_eq!(table.cnt(), 1);
    assert_eq!(table.total_size(), u64::MAX);
}

#[test]
fn removes_only_registered_bytes_and_preserves_both_ends() {
    let mut table = MemBlockType::new();
    for (start, end) in [(0, 10), (20, 30), (40, 50), (60, 70)] {
        table.add_range(&PhysRange::new(start, end)).unwrap();
    }
    table.remove_range(&PhysRange::new(10, 20)).unwrap();
    assert_eq!(table.total_size(), 40);
    table.remove_range(&PhysRange::new(5, 45)).unwrap();
    table.remove_range(&PhysRange::new(46, 49)).unwrap();
    let bounds: Vec<_> = table.regions().iter().map(|r| (r.start.value(), r.end.value())).collect();
    assert_eq!(bounds, [(0, 5), (45, 46), (49, 50), (60, 70)]);
    assert_eq!(table.cnt(), 4);
    assert_eq!(table.total_size(), 17);
    table.remove_range(&PhysRange::new(0, u64::MAX)).unwrap();
    assert!(table.regions().is_empty());
    assert_eq!(table.total_size(), 0);
}

#[test]
fn full_table_rejects_a_split_but_allows_trimming() {
    let mut table = MemBlockType::new();
    for base in (0..128).step_by(4) {
        table.add_range(&PhysRange::new(base, base + 3)).unwrap();
    }
    assert_eq!(table.remove_range(&PhysRange::new(1, 2)), Err(MemBlockError::RegionsFull));
    for (start, end) in [(1, 1), (2, 1)] {
        assert_eq!(
            table.remove_range(&PhysRange::new(start, end)),
            Err(MemBlockError::InvalidRange)
        );
    }
    for (i, region) in table.regions().iter().enumerate() {
        let base = i as u64 * 4;
        assert_eq!((region.start.value(), region.end.value()), (base, base + 3));
    }
    assert_eq!(table.cnt(), 32);
    assert_eq!(table.total_size(), 96);
    table.remove_range(&PhysRange::new(2, 5)).unwrap();
    assert_eq!(table.regions()[0].end.value(), 2);
    assert_eq!(table.regions()[1].start.value(), 5);
    assert_eq!(table.cnt(), 32);
    assert_eq!(table.total_size(), 94);
}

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
    assert_eq!(mb.memory().total_size(), 95);
    assert_eq!(mb.reserved().total_size(), 80);
    assert_eq!(mb.device().total_size(), 16);
    assert_eq!(mb.share().total_size(), 16);
}

#[test]
fn handing_off_free_ram_includes_released_subranges() {
    let mut mb = Memblock::new();
    mb.add_memory(&PhysRange::new(0, 128)).unwrap();
    mb.add_share(&PhysRange::new(128, 160)).unwrap();
    mb.add_device(&PhysRange::new(160, 192)).unwrap();
    mb.add_memory(&PhysRange::new(192, 224)).unwrap();
    mb.reserve(&PhysRange::new(16, 96)).unwrap();
    assert_eq!(mb.alloc(16, 16).unwrap().value(), 0);

    mb.free(&PhysRange::new(16, 32)).unwrap();
    mb.free(&PhysRange::new(64, 80)).unwrap();
    let free: Vec<_> = mb.free_ranges().map(|r| (r.start.value(), r.end.value())).collect();
    assert_eq!(free, [(16, 32), (64, 80), (96, 128), (192, 224)]);
    assert_eq!(mb.reserved().total_size(), 64);
}

#[test]
fn allocates_top_down_around_a_reservation_spanning_two_ram_ranges() {
    let mut mb = Memblock::new();
    mb.add_memory(&PhysRange::new(0, 32)).unwrap();
    mb.add_memory(&PhysRange::new(64, 96)).unwrap();
    mb.reserve(&PhysRange::new(12, 72)).unwrap();
    mb.set_bottom_up(false);
    assert_eq!(mb.alloc(12, 8).unwrap().value(), 80);
    assert_eq!(mb.alloc(10, 4).unwrap().value(), 0);
    mb.set_bottom_up(true);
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
    assert_eq!(mb.reserved().cnt(), 32);
    assert_eq!(mb.reserved().total_size(), 32);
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
    assert_eq!(mb.reserved().cnt(), 32);
    assert_eq!(mb.reserved().total_size(), 33 * page);
}

#[test]
fn full_table_allocates_the_highest_mergeable_page() {
    let mut mb = full_reservation_table();
    let page = u64::SZ_4K;
    mb.set_bottom_up(false);
    assert_eq!(mb.alloc(page, page), Ok(PhysAddr::from(65 * page)));
    assert_eq!(mb.reserved().cnt(), 32);
    assert_eq!(mb.reserved().total_size(), 33 * page);
}

#[test]
fn full_table_skips_unmergeable_gaps_and_can_join_at_a_ram_boundary() {
    for (bottom_up, expected) in [(true, 32), (false, 88)] {
        let mut mb = Memblock::new();
        mb.set_bottom_up(bottom_up);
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
        assert_eq!(mb.reserved().cnt(), 32);
    }
}
