// SPDX-License-Identifier: Apache-2.0
//! 发布根任务启动信息，并为本核可用内存发放初始 Untyped 能力。

use moa_boot::BootInfo;
use moa_sizes::Sizes;
use moa_uapi::{
    BootMemory, BootMemoryKind, BootTable, HwCap, IpcBuffer, ObjectType, PhysRange, RootBootInfo,
    UntypedOp,
};

use super::cap::MappingSlots;
use crate::arch;
use crate::config::{CpuCap, KernelConfig};
use crate::init::memblock::Memblock;
use crate::init::paging::RootPages;
use crate::kernel::CapabilitySlot;
use crate::object::UntypedCap;

#[moa_sec_macros::init]
fn memory_regions(
    memblock: &Memblock,
    mut visit: impl FnMut(usize, &PhysRange, BootMemoryKind),
) -> usize {
    let mut count = 0;
    let mut region = |range: &PhysRange, kind| {
        let mut start = moa_align::align_up(range.start.value(), u64::SZ_4K);
        let limit = if kind == BootMemoryKind::Device { 1 << 48 } else { u64::SZ_64T };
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
    for range in memblock.device().regions() {
        region(range, BootMemoryKind::Device);
    }
    count
}

/// 本核启动校验通过后可向 EL0 通告的能力。
const fn user_hwcap(cap: &CpuCap) -> [u64; HwCap::WORDS] {
    let mut hwcap = HwCap::Fp.word_mask() | HwCap::Asimd.word_mask();
    if cap.has_crc32 {
        hwcap |= HwCap::Crc32.word_mask();
    }
    if cap.has_atomics {
        hwcap |= HwCap::Atomics.word_mask();
    }
    [hwcap, 0, 0]
}

/// 从栈区上界向下紧排启动信息，保持初始 SP 对齐。
#[moa_sec_macros::init]
fn bootinfo_offset(bytes: usize) -> Option<usize> {
    Some(moa_align::align_down(usize::SZ_4K.checked_sub(bytes)?, usize::SZ_16))
}

#[moa_sec_macros::init]
pub(super) unsafe fn publish_regions<C: KernelConfig>(
    memblock: &Memblock,
    boot: &BootInfo,
    pages: &RootPages,
    mappings: &MappingSlots,
    cnode: *mut CapabilitySlot,
    radix: u8,
    spis: &[u16],
) -> u64 {
    let regions = memory_regions(memblock, |_, _, _| {});
    let bytes = size_of::<RootBootInfo>() + regions * size_of::<BootMemory>() + size_of_val(spis);
    let offset = bootinfo_offset(bytes).unwrap() as u64;
    let info_address = boot.root_task.stack.top - u64::SZ_4K + offset;
    assert!(info_address > boot.root_task.stack.base);
    // SAFETY: 已按最终表项数检查容量，最高栈页由本核独占写入。
    unsafe {
        let info = (arch::phys_to_virt(pages.stack_page) + offset) as *mut RootBootInfo;
        let records = info.add(1).cast::<BootMemory>();
        let mut next = mappings.page_tables.end;
        memory_regions(memblock, |index, range, kind| {
            records.add(index).write(BootMemory { range: *range, slot: next, kind });
            assert!(next < 1 << radix);
            cnode.add(arch::word_to_usize(next)).write(CapabilitySlot::new(
                UntypedCap::new_untyped(range.start, range.end.value() - range.start.value(), kind)
                    .into_raw(),
            ));
            next += 1;
        });
        let spi = records.add(regions).cast::<u16>();
        spi.copy_from_nonoverlapping(spis.as_ptr(), spis.len());
        info.write(RootBootInfo {
            cpuid: boot.cpuid,
            cnode_radix: u32::from(radix),
            first_free_slot: next,
            ipc_buffer: pages.ipc_address as *mut IpcBuffer,
            stack_base: boot.root_task.stack.base,
            memory: BootTable {
                offset: (size_of::<RootBootInfo>() as u64).truncate(),
                count: (regions as u64).truncate(),
            },
            spi_intids: BootTable {
                offset: ((spi.addr() - info.addr()) as u64).truncate(),
                count: boot.spi_intids.count,
            },
            cpu_count: u64::from(boot.cpus.count),
            app_package: boot.app_package,
            dma_cache_alignment: C::DMA_CACHE_ALIGNMENT,
            hwcap: const { user_hwcap(&C::CPU_CAP) },
            image_frames: mappings.image_frames,
            stack_frames: mappings.stack_frames,
            page_tables: mappings.page_tables,
            domain_count: boot.domain_count,
        });
    }
    info_address
}

#[cfg(test)]
mod tests {
    use moa_sizes::Sizes;
    use moa_uapi::{BootMemoryKind, PhysRange};

    use super::{CpuCap, Memblock, bootinfo_offset, memory_regions, user_hwcap};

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
            let count = memory_regions(&memblock, |index, range, kind| {
                assert_eq!(kind, BootMemoryKind::Private);
                assert_eq!(range.start.value(), next);
                next += chunks[index];
                assert_eq!(range.end.value(), next);
            });
            assert_eq!(count, chunks.len());
        }
    }

    #[test]
    fn user_hwcap_adds_only_enabled_and_supported_extensions_to_the_abi() {
        let base = CpuCap { has_gicv3: true, has_sve: true, ..CpuCap::NONE };
        assert_eq!(user_hwcap(&base), [0x3, 0, 0]);
        assert_eq!(user_hwcap(&CpuCap { has_crc32: true, ..base }), [0x83, 0, 0]);
        assert_eq!(user_hwcap(&CpuCap { has_atomics: true, ..base }), [0x103, 0, 0]);
    }
}
