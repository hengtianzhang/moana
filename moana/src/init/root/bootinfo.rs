// SPDX-License-Identifier: Apache-2.0
//! Publish root task startup information, and allocate an initial untyped capability for the memory
//! available to this core.

use moa_boot::BootInfo;
use moa_sizes::Sizes;
use moa_uapi::{
    BootMemory, BootMemoryKind, BootTable, IpcBuffer, ObjectType, PhysAddr, PhysRange,
    RootBootInfo, UntypedOp,
};

use super::cap::MappingSlots;
use crate::arch;
use crate::config::KernelConfig;
use crate::init::layout;
use crate::init::memblock::Memblock;
use crate::init::paging::RootPages;
use crate::kernel::CapabilitySlot;
use crate::object::UntypedCap;

#[moa_sec_macros::init]
fn memory_regions(
    memblock: &Memblock,
    app_package: &PhysRange,
    ram_end: u64,
    mut visit: impl FnMut(usize, &PhysRange, BootMemoryKind),
) -> usize {
    let mut count = 0;
    let mut region = |range: &PhysRange, kind| {
        let mut start = moa_align::align_up(range.start.value(), u64::SZ_4K);
        let limit = if kind == BootMemoryKind::Device { 1 << 48 } else { ram_end };
        let end = moa_align::align_down(range.end.value().min(limit), u64::SZ_4K);
        while start < end {
            let size = end - start;
            let chunk = if size <= UntypedOp::MAX_EXACT_SIZE {
                size
            } else {
                1 << moa_align::floor_log2(size.min(1 << ObjectType::MAX_SIZE_BITS))
            };
            visit(count, &PhysRange::new(start, start + chunk), kind);
            start += chunk;
            count += 1;
        }
    };
    for range in memblock.free_ranges() {
        region(&range, BootMemoryKind::Private);
    }
    for range in memblock.share().regions() {
        region(range, BootMemoryKind::Shared);
    }
    let app = layout::app_package_pages(app_package);
    if !app.is_empty() {
        region(&app, BootMemoryKind::Shared);
    }
    for range in memblock.device().regions() {
        region(range, BootMemoryKind::Device);
    }
    count
}

/// Start information is tightly packed from the upper bound of the stack region, maintaining
/// initial SP alignment.
#[moa_sec_macros::init]
fn bootinfo_offset(bytes: usize) -> Option<usize> {
    Some(moa_align::align_down(usize::SZ_4K.checked_sub(bytes)?, usize::SZ_16))
}

/// Save the startup information required by the root task, and copy the SPI table to a fixed
/// location at the top of the stack.
#[moa_sec_macros::init]
pub(super) unsafe fn prepare_bootinfo<C: KernelConfig>(
    boot: &BootInfo,
    pages: &RootPages,
    mappings: &MappingSlots,
    radix: u8,
    pmu_events: &[u64; 2],
) -> RootBootInfo {
    let stack = arch::phys_to_virt_ptr::<C, u16>(pages.stack_page);
    // SAFETY: SPI trailing table is valid, the root task stack top page is exclusively held by this
    // core and does not overlap with the trailing table.
    unsafe {
        let spis = boot.spi_intids();
        let spi_index = usize::SZ_4K / size_of::<u16>() - spis.len();
        stack.add(spi_index).copy_from_nonoverlapping(spis.as_ptr(), spis.len());
    }
    RootBootInfo {
        cpuid: boot.cpuid,
        cnode_radix: u32::from(radix),
        first_free_slot: mappings.page_tables.end,
        ipc_buffer: pages.ipc_address as *mut IpcBuffer,
        stack_base: boot.root_task.stack.base,
        memory: BootTable { offset: (size_of::<RootBootInfo>() as u64).truncate(), count: 0 },
        spi_intids: BootTable { offset: 0, count: boot.spi_intids.count },
        cpu_count: u64::from(boot.cpus.count),
        app_package: boot.app_package,
        dma_cache_alignment: C::DMA_CACHE_ALIGNMENT,
        hwcap: const { C::CPU_CAP.user_hwcap() },
        image_frames: mappings.image_frames,
        stack_frames: mappings.stack_frames,
        page_tables: mappings.page_tables,
        domain_count: boot.domain_count,
        pmu_events: *pmu_events,
        lpi_intids: boot.lpi_intids,
    }
}

/// Publish Untyped capabilities and their lookup table using the memory layout after the final
/// allocation and reclamation.
#[moa_sec_macros::init]
pub(super) unsafe fn publish_regions<C: KernelConfig>(
    memblock: &Memblock,
    stack_page: PhysAddr,
    cnode: *mut CapabilitySlot,
    header: &mut RootBootInfo,
) -> u64 {
    let ram_end = const { C::PHYS_BASE.value() + arch::RAM_WINDOW_SIZE };
    let regions = memory_regions(memblock, &header.app_package, ram_end, |_, _, _| {});
    let spi_bytes = header.spi_intids.count as usize * size_of::<u16>();
    let spi_offset = usize::SZ_4K - spi_bytes;
    let bytes = size_of::<RootBootInfo>() + regions * size_of::<BootMemory>() + spi_bytes;
    let offset = bootinfo_offset(bytes).unwrap();
    header.memory.count = (regions as u64).truncate();
    header.spi_intids.offset = ((spi_offset - offset) as u64).truncate();
    // SAFETY: Capacity has been verified against the final number of entries. The root CNode and
    // topmost stack page remain exclusively owned by this core.
    unsafe {
        let info = (arch::phys_to_virt::<C>(stack_page) + offset as u64) as *mut RootBootInfo;
        let records = info.add(1).cast::<BootMemory>();
        let mut next = header.first_free_slot;
        memory_regions(memblock, &header.app_package, ram_end, |index, range, kind| {
            records.add(index).write(BootMemory { range: *range, slot: next, kind });
            assert!(next < 1 << header.cnode_radix);
            cnode.add(arch::word_to_usize(next)).write(CapabilitySlot::new(
                UntypedCap::new_untyped(range.start, range.end.value() - range.start.value(), kind)
                    .into_raw(),
            ));
            next += 1;
        });
        header.first_free_slot = next;
        info.copy_from_nonoverlapping(header, 1);
    }
    offset as u64
}

#[cfg(test)]
mod tests {
    use moa_sizes::Sizes;
    use moa_uapi::{BootMemoryKind, PhysRange};

    use super::{Memblock, bootinfo_offset, memory_regions};
    use crate::arch::RAM_WINDOW_SIZE;

    #[test]
    fn bootinfo_fits_in_top_stack_page_or_is_rejected() {
        let capacity = usize::SZ_4K;
        assert_eq!(bootinfo_offset(capacity + 1), None);
        assert_eq!(bootinfo_offset(capacity), Some(0));
        assert_eq!(bootinfo_offset(capacity - 15), Some(0));
        assert_eq!(bootinfo_offset(capacity - 16), Some(16));
    }

    #[test]
    fn boot_ranges_use_the_wider_exact_encoding() {
        for chunks in [&[u64::SZ_32G + u64::SZ_8G][..], &[u64::SZ_128G, u64::SZ_8G][..]] {
            let mut memblock = Memblock::new();
            let start = u64::SZ_4K;
            let end = start + chunks.iter().sum::<u64>();
            memblock.add_memory(&PhysRange::new(start, end)).unwrap();
            let mut next = start;
            let count = memory_regions(
                &memblock,
                &PhysRange::new(0, 0),
                RAM_WINDOW_SIZE,
                |index, range, kind| {
                    assert_eq!(kind, BootMemoryKind::Private);
                    assert_eq!(range.start.value(), next);
                    next += chunks[index];
                    assert_eq!(range.end.value(), next);
                },
            );
            assert_eq!(count, chunks.len());
        }
    }

    #[test]
    fn publishes_ram_above_the_device_window_size() {
        let mut memblock = Memblock::new();
        let end = u64::SZ_128T - u64::SZ_4K;
        let page = end - u64::SZ_4K;
        memblock.add_memory(&PhysRange::new(page, end)).unwrap();
        let count = memory_regions(
            &memblock,
            &PhysRange::new(0, 0),
            RAM_WINDOW_SIZE,
            |index, range, kind| {
                assert_eq!(index, 0);
                assert_eq!(*range, PhysRange::new(page, end));
                assert_eq!(kind, BootMemoryKind::Private);
            },
        );
        assert_eq!(count, 1);
    }

    #[test]
    fn publishes_dedicated_package_pages_as_shared_without_extending_other_grants() {
        let mut memblock = Memblock::new();
        memblock.add_share(&PhysRange::new(0x2000, 0x3000)).unwrap();
        memblock.add_memory(&PhysRange::new(0x4000, 0x5000)).unwrap();
        let package = PhysRange::new(0x3000, 0x3300);
        let expected = [
            (0x4000, 0x5000, BootMemoryKind::Private),
            (0x2000, 0x3000, BootMemoryKind::Shared),
            (0x3000, 0x4000, BootMemoryKind::Shared),
        ];
        let count = memory_regions(&memblock, &package, RAM_WINDOW_SIZE, |index, range, kind| {
            let (start, end, expected_kind) = expected[index];
            assert_eq!(*range, PhysRange::new(start, end));
            assert_eq!(kind, expected_kind);
        });
        assert_eq!(count, expected.len());
    }
}
