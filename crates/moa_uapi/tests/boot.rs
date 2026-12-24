// SPDX-License-Identifier: Apache-2.0
//! Root task startup information layout test.

#![cfg(target_pointer_width = "64")]

use core::mem::offset_of;
use core::ptr;

use moa_uapi::{
    BootLpis, BootMemory, BootSlots, BootTable, HwCap, PhysRange, PmuEvent, RootBootInfo,
};

#[test]
fn root_boot_info_packs_cpu_id_and_cnode_radix_into_first_word() {
    let _: fn(&RootBootInfo) -> u32 = |info| info.cnode_radix;
    assert_eq!(offset_of!(RootBootInfo, cpuid), 0);
    assert_eq!(offset_of!(RootBootInfo, cnode_radix), 4);
    assert_eq!(offset_of!(RootBootInfo, first_free_slot), 8);
    assert_eq!(offset_of!(RootBootInfo, ipc_buffer), 16);
    assert_eq!(size_of::<RootBootInfo>(), 184);
}

#[test]
fn root_boot_info_uses_relative_table_descriptors() {
    let _: fn(&RootBootInfo) -> BootTable = |info| info.memory;
    let _: fn(&RootBootInfo) -> BootTable = |info| info.spi_intids;
    assert_eq!(offset_of!(BootTable, offset), 0);
    assert_eq!(offset_of!(BootTable, count), 4);
    assert_eq!(size_of::<BootTable>(), 8);
    assert_eq!(offset_of!(RootBootInfo, memory), 32);
    assert_eq!(offset_of!(RootBootInfo, spi_intids), 40);
}

#[test]
fn boot_table_borrows_exactly_the_declared_items() {
    #[repr(C)]
    struct BootBlock {
        table: BootTable,
        values: [u64; 3],
    }

    let block = BootBlock {
        table: BootTable {
            offset: u32::try_from(offset_of!(BootBlock, values)).unwrap(),
            count: 2,
        },
        values: [10, 20, 30],
    };
    let _ = ptr::from_ref(&block).expose_provenance();
    // SAFETY: The exposed pointer covers the entire boot block, and the trailing table is aligned
    // to u64 and valid.
    let items = unsafe { block.table.as_slice::<u64>(&block) };
    assert_eq!(items, &block.values[..2]);
    assert_eq!(items.as_ptr(), block.values.as_ptr());
}

#[test]
fn root_boot_info_reports_the_local_lpi_range() {
    let _: fn(&RootBootInfo) -> BootLpis = |info| info.lpi_intids;
    assert_eq!(size_of::<BootLpis>(), 8);
    assert_eq!(offset_of!(BootLpis, base), 0);
    assert_eq!(offset_of!(BootLpis, count), 4);
    assert_eq!(offset_of!(RootBootInfo, lpi_intids), 176);
}

#[test]
fn root_boot_info_reports_the_slot_ranges_for_mapped_objects() {
    assert_eq!(size_of::<BootSlots>(), 16);
    assert_eq!(offset_of!(RootBootInfo, image_frames), 104);
    assert_eq!(offset_of!(RootBootInfo, stack_frames), 120);
    assert_eq!(offset_of!(RootBootInfo, page_tables), 136);
}

#[test]
fn root_boot_info_reports_the_local_domain_count() {
    let _: fn(&RootBootInfo) -> u32 = |info| info.domain_count;
    assert_eq!(offset_of!(RootBootInfo, domain_count), 152);
}

#[test]
fn root_boot_info_uses_a_physical_range_for_the_app_package() {
    let _: fn(&RootBootInfo) -> PhysRange = |info| info.app_package;
    assert_eq!(size_of::<PhysRange>(), 16);
    assert_eq!(offset_of!(RootBootInfo, app_package), 56);
}

#[test]
fn root_boot_info_exposes_dma_cache_alignment() {
    let _: fn(&RootBootInfo) -> usize = |info| info.dma_cache_alignment;
    assert_eq!(offset_of!(RootBootInfo, dma_cache_alignment), 72);
}

#[test]
fn root_boot_info_queries_hwcap_and_pmu_events() {
    assert_eq!(offset_of!(RootBootInfo, hwcap), 80);
    assert_eq!(offset_of!(RootBootInfo, pmu_events), 160);
    let empty = BootTable { offset: 0, count: 0 };
    let empty_slots = BootSlots { start: 0, end: 0 };
    let mut info = RootBootInfo {
        cpuid: 0,
        cnode_radix: 0,
        first_free_slot: 0,
        ipc_buffer: ptr::null_mut(),
        stack_base: 0,
        memory: empty,
        spi_intids: empty,
        cpu_count: 1,
        app_package: PhysRange::new(0, 0),
        dma_cache_alignment: 0,
        hwcap: [1 << 7, 1 << 63, 1],
        image_frames: empty_slots,
        stack_frames: empty_slots,
        page_tables: empty_slots,
        domain_count: 1,
        pmu_events: [(1 << 0x08) | (1 << 0x11), 1 << 63],
        lpi_intids: BootLpis { base: 8192, count: 0 },
    };
    assert!(info.has_hwcap(HwCap::Crc32));
    assert!(info.has_hwcap(HwCap::Poe));
    assert!(info.has_hwcap(HwCap::MteFar));
    assert!(!info.has_hwcap(HwCap::Atomics));
    assert!(!info.has_hwcap(HwCap::Dcpodp));
    assert!(info.has_pmu_event(PmuEvent::CPU_CYCLES));
    assert!(info.has_pmu_event(PmuEvent::INST_RETIRED));
    assert!(info.has_pmu_event(PmuEvent::from(0x403f)));
    assert!(!info.has_pmu_event(PmuEvent::from(0x00c0)));
    assert!(!info.has_pmu_event(PmuEvent::SAMPLE_POP));
    info.pmu_events = [0; 2];
    assert!(!info.has_pmu_event(PmuEvent::CPU_CYCLES));
    assert!(!info.has_pmu_event(PmuEvent::INST_RETIRED));
    assert!(!info.has_pmu_event(PmuEvent::from(0x403f)));
}

#[test]
fn boot_memory_uses_a_physical_range() {
    let _: fn(&BootMemory) -> PhysRange = |memory| memory.range;
    assert_eq!(offset_of!(BootMemory, range), 0);
    assert_eq!(offset_of!(BootMemory, slot), 16);
    assert_eq!(size_of::<BootMemory>(), 32);
}
