// SPDX-License-Identifier: Apache-2.0
//! 根任务启动信息布局测试。

#![cfg(target_pointer_width = "64")]

use core::mem::offset_of;

use moa_uapi::{BootMemory, BootTable, PhysRange, RootBootInfo};

#[test]
fn root_boot_info_packs_cpu_id_and_cnode_radix_into_first_word() {
    let _: fn(&RootBootInfo) -> u32 = |info| info.cnode_radix;
    assert_eq!(offset_of!(RootBootInfo, cpuid), 0);
    assert_eq!(offset_of!(RootBootInfo, cnode_radix), 4);
    assert_eq!(offset_of!(RootBootInfo, first_free_slot), 8);
    assert_eq!(offset_of!(RootBootInfo, ipc_buffer), 16);
    assert_eq!(size_of::<RootBootInfo>(), 80);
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
fn boot_memory_uses_a_physical_range() {
    let _: fn(&BootMemory) -> PhysRange = |memory| memory.range;
    assert_eq!(offset_of!(BootMemory, range), 0);
    assert_eq!(offset_of!(BootMemory, first_slot), 16);
    assert_eq!(size_of::<BootMemory>(), 32);
}
