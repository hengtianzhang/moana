// SPDX-License-Identifier: Apache-2.0
//! 从本核 memblock 建立首个线程、调度上下文和初始能力。
use core::{ptr, slice};

use moa_boot::{BootCpu, BootInfo, FIRST_SPI, MAX_GIC_IRQS, PAGE_SIZE};
use moa_sizes::Sizes;
use moa_time::Tick;
use moa_uapi::{
    BootMemory, BootMemoryKind, BootSlots, BootTable, CAP_ADDRESS_BITS, CapData, CapRights,
    InitialCap, IpcBuffer, ObjectType, PhysRange, RootBootInfo, UntypedOp,
};

use super::memblock::Memblock;
use super::paging::RootPages;
use super::{boot, paging};
use crate::arch::{self, TrapFrame};
use crate::config;
use crate::config::KernelConfig;
use crate::kernel::{
    CapabilitySlot, DomainEntry, KERNEL, KernelState, Mapping, ReadyDomain, ReadyQueues,
};
use crate::object::{
    AsidControlCap, AsidPool, AsidPoolCap, AsidTable, CNodeCap, DomainControlCap, FpContext,
    FpContextCap, FrameCap, IrqControlCap, IrqState, PageTableCap, PageTableMapping,
    PowerControlCap, Refill, SchedContext, SchedContextCap, SchedControlCap, Tcb, TcbCap, TcbSlot,
    ThreadState, UntypedCap, VSpaceCap,
};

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

const FIRST_DYNAMIC_SLOT: u64 = InitialCap::ALL.last().unwrap().value() + 1;

const ROOT_ASID: u16 = 1;

const ROOT_SC_BYTES: u64 = u64::SZ_256;
const ROOT_SC_CAPACITY: u64 =
    (ROOT_SC_BYTES - size_of::<SchedContext>() as u64) / size_of::<Refill>() as u64;

struct MappingSlots {
    image_frames: BootSlots,
    stack_frames: BootSlots,
    page_tables: BootSlots,
}

impl MappingSlots {
    #[moa_sec_macros::init]
    unsafe fn new(pages: &RootPages, stack_base: u64) -> Self {
        let mut image_end = FIRST_DYNAMIC_SLOT;
        let mut stack_pages = 0;
        let mut table_pages = 0;
        // SAFETY: 内核 RAM 窗口已安装，根任务页表尚未启用。
        unsafe {
            pages.visit_mappings(|_, address, bits| {
                if bits > PAGE_SIZE.ilog2() {
                    table_pages += 1;
                } else if address >= stack_base {
                    stack_pages += 1;
                } else if address != pages.ipc_address {
                    image_end += 1;
                }
            });
        }
        let stack_end = image_end + stack_pages;
        Self {
            image_frames: BootSlots { start: FIRST_DYNAMIC_SLOT, end: image_end },
            stack_frames: BootSlots { start: image_end, end: stack_end },
            page_tables: BootSlots { start: stack_end, end: stack_end + table_pages },
        }
    }

    #[moa_sec_macros::init]
    unsafe fn install(&self, pages: &RootPages, stack_base: u64, cnode: *mut CapabilitySlot) {
        let mut image = self.image_frames.start;
        let mut stack = self.stack_frames.start;
        let mut tables = self.page_tables.start;
        // SAFETY: 根任务页表未改变，各目标槽均由同一次遍历计数预留。
        unsafe {
            pages.visit_mappings(|physical, address, bits| {
                let (slot, cap) = if bits > PAGE_SIZE.ilog2() {
                    let mapping = PageTableMapping::new(ROOT_ASID, address, bits);
                    let cap = PageTableCap::new_page_table(physical, mapping).into_raw();
                    (&mut tables, cap)
                } else if address == pages.ipc_address {
                    // IPC buffer 页已经占用固定能力槽。
                    return;
                } else {
                    let slot = if address >= stack_base { &mut stack } else { &mut image };
                    let mapping = Mapping::new(ROOT_ASID, address);
                    let cap = FrameCap::new_frame(physical, mapping, CapRights::ALL, 12, false);
                    (slot, cap.into_raw())
                };
                cnode.add(arch::word_to_usize(*slot)).write(CapabilitySlot::new(cap));
                *slot += 1;
            });
        }
        assert_eq!(image, self.image_frames.end);
        assert_eq!(stack, self.stack_frames.end);
        assert_eq!(tables, self.page_tables.end);
    }
}

/// 为启动对象分配清零且满足其类型对齐的物理存储。
#[moa_sec_macros::init]
unsafe fn allocate<T>(memblock: &mut Memblock, bytes: u64, align: u64) -> *mut T {
    let pa = memblock.alloc(bytes, align.max(align_of::<T>() as u64)).unwrap();
    let address = arch::phys_to_virt(pa);
    // SAFETY: 调用方已安装 RAM 窗口，本核独占 memblock 分配的字节。
    unsafe {
        ptr::write_bytes(address as *mut u8, 0, arch::word_to_usize(bytes));
    }
    address as *mut T
}

/// 将启动表复制到本核的常驻 RAM。
///
/// # Safety
/// RAM 窗口须已安装，表项须占用存储。分配区须保留至本内核停止使用。
#[moa_sec_macros::init]
unsafe fn copy_boot_table<T: Copy + 'static>(memblock: &mut Memblock, table: &[T]) -> &'static [T] {
    if table.is_empty() {
        return &[];
    }
    let storage = memblock.alloc(size_of_val(table) as u64, align_of::<T>() as u64).unwrap();
    let dest = arch::phys_to_virt_ptr::<T>(storage);
    // SAFETY: memblock 保留与启动表不相交的常驻内存，复制后仅共享读取。
    unsafe {
        dest.copy_from_nonoverlapping(table.as_ptr(), table.len());
        slice::from_raw_parts(dest, table.len())
    }
}

#[moa_sec_macros::init]
unsafe fn root_cnode(
    memblock: &mut Memblock,
    pages: &RootPages,
    mappings: &MappingSlots,
    tcb: *mut Tcb,
    sc: *mut SchedContext,
    pool: *mut AsidPool,
) -> (*mut CapabilitySlot, u8) {
    // SAFETY: 传入的对象来自本核独占启动分配，目标槽刚刚清零。
    unsafe {
        let first_slot = mappings.page_tables.end;
        // 根 CNode 分配也可能分割区间，按启动信息页能容纳的表项数预留槽。
        let grants = (usize::SZ_4K - size_of::<RootBootInfo>()) / size_of::<BootMemory>();
        let slots = (arch::word_to_usize(first_slot) + grants + 256).next_power_of_two();
        let bytes = (slots * size_of::<CapabilitySlot>()) as u64;
        let cnode = allocate::<CapabilitySlot>(memblock, bytes, bytes);
        let radix = moa_align::floor_log2(slots).truncate();
        let root_cap = CNodeCap::new_cnode(
            arch::virt_to_phys(cnode as u64),
            CapData::cnode(0, CAP_ADDRESS_BITS - u64::from(radix)),
            CapRights::ALL,
            radix,
        );
        cnode
            .add(arch::word_to_usize(InitialCap::RootCNode.value()))
            .write(CapabilitySlot::new(root_cap.into_raw()));
        for (slot, cap) in [
            (InitialCap::RootTcb, TcbCap::new_tcb(arch::virt_to_phys(tcb as u64)).into_raw()),
            (InitialCap::RootVSpace, VSpaceCap::new_vspace(pages.pgd, ROOT_ASID).into_raw()),
            (
                InitialCap::AsidPool,
                AsidPoolCap::new_registered(arch::virt_to_phys(pool as u64), 0).into_raw(),
            ),
            (
                InitialCap::IpcBufferFrame,
                FrameCap::new_frame(
                    pages.ipc_page,
                    Mapping::new(ROOT_ASID, pages.ipc_address),
                    CapRights::ALL,
                    12,
                    false,
                )
                .into_raw(),
            ),
        ] {
            cnode.add(arch::word_to_usize(slot.value())).write(CapabilitySlot::new(cap));
        }
        for (slot, cap) in [
            (
                InitialCap::RootFpContext,
                FpContextCap::new_with_rights_phys(
                    CapRights::ALL,
                    arch::virt_to_phys((*tcb).fp as u64),
                )
                .into_raw(),
            ),
            (
                InitialCap::RootSchedContext,
                SchedContextCap::new_sched_context(arch::virt_to_phys(sc as u64), ROOT_SC_CAPACITY)
                    .into_raw(),
            ),
            (InitialCap::SchedControl, SchedControlCap::new_with_rights(CapRights::ALL).into_raw()),
            (InitialCap::IrqControl, IrqControlCap::new_with_rights(CapRights::ALL).into_raw()),
            (InitialCap::AsidControl, AsidControlCap::new_with_rights(CapRights::ALL).into_raw()),
            (
                InitialCap::DomainControl,
                DomainControlCap::new_with_rights(CapRights::ALL).into_raw(),
            ),
            (InitialCap::PowerControl, PowerControlCap::new_with_rights(CapRights::ALL).into_raw()),
        ] {
            cnode.add(arch::word_to_usize(slot.value())).write(CapabilitySlot::new(cap));
        }
        for (slot, dest) in [
            (InitialCap::RootCNode, &raw mut (*tcb).slots[TcbSlot::CSpace.value()]),
            (InitialCap::RootVSpace, &raw mut (*tcb).slots[TcbSlot::VSpace.value()]),
            (InitialCap::IpcBufferFrame, &raw mut (*tcb).slots[TcbSlot::IpcBuffer.value()]),
        ] {
            let source = cnode.add(arch::word_to_usize(slot.value()));
            let cap = KernelState::derive_cap(source, &(*source).cap).unwrap();
            KernelState::insert_cap(source, dest, cap);
        }

        (cnode, radix)
    }
}

/// 从栈区上界向下紧排启动信息，保持初始 SP 对齐。
#[moa_sec_macros::init]
fn bootinfo_offset(bytes: usize) -> Option<usize> {
    Some(moa_align::align_down(usize::SZ_4K.checked_sub(bytes)?, usize::SZ_16))
}

#[moa_sec_macros::init]
unsafe fn publish_regions<C: KernelConfig>(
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
            hwcap: const { config::user_hwcap(&C::CPU_CAP) },
            image_frames: mappings.image_frames,
            stack_frames: mappings.stack_frames,
            page_tables: mappings.page_tables,
            domain_count: boot.domain_count,
        });
    }
    info_address
}

/// # Safety
/// 启动映射覆盖本核私有 RAM，加载器交接的页表、镜像均已预留。
#[moa_sec_macros::init]
pub(super) unsafe fn start<C: KernelConfig>(
    memblock: &mut Memblock,
    boot: &BootInfo,
    image: &PhysRange,
) -> ! {
    let cpus = unsafe { boot::boot_table::<BootCpu>(boot, boot.cpus) };
    let spis = unsafe { boot::boot_table::<u16>(boot, boot.spi_intids) };
    let tcb = unsafe {
        let pages = paging::init_root_vspace(memblock, boot).unwrap();
        let resume_idmap = paging::init_resume_idmap(memblock).unwrap();
        paging::init_paging::<C>(memblock, image).unwrap();
        let mut k = KERNEL.fake_lock();
        k.power.resume.idmap = resume_idmap.value();

        k.topology.cpus = copy_boot_table(memblock, cpus);

        let domains = boot.domain_count as usize;
        let ready = allocate::<ReadyDomain>(
            memblock,
            (domains * size_of::<ReadyDomain>()) as u64,
            align_of::<ReadyDomain>() as u64,
        );
        k.sched.ready = ReadyQueues::from_storage(ready, domains);
        let entries = allocate::<DomainEntry>(
            memblock,
            (domains * size_of::<DomainEntry>()) as u64,
            align_of::<DomainEntry>() as u64,
        );
        k.sched.domains.init_entries(slice::from_raw_parts_mut(entries, domains));

        let irq_count = boot.irq_count as usize;
        assert!(
            (FIRST_SPI..MAX_GIC_IRQS as usize).contains(&irq_count) && irq_count.is_multiple_of(32)
                || irq_count == MAX_GIC_IRQS as usize,
            "invalid GIC INTID count"
        );
        let lines = allocate::<*mut IrqState>(
            memblock,
            (irq_count * size_of::<*mut IrqState>()) as u64,
            align_of::<*mut IrqState>() as u64,
        );
        k.irq.lines = slice::from_raw_parts_mut(lines, irq_count);
        let banks = irq_count.div_ceil(32);
        let routes =
            allocate::<u32>(memblock, (banks * size_of::<u32>()) as u64, align_of::<u32>() as u64);
        let routes = slice::from_raw_parts_mut(routes, banks);
        for &irq in spis {
            let irq = usize::from(irq);
            assert!((FIRST_SPI..irq_count).contains(&irq));
            routes[irq / 32] |= 1 << (irq % 32);
        }
        k.irq.routed_spis = routes;

        let irqchip_data = boot::boot_table::<u8>(boot, boot.irqchip_data);
        k.init_ipi::<C>(copy_boot_table(memblock, irqchip_data));
        if C::DEEP_SLEEP.is_some_and(|state| state.save_distributor) {
            let (bytes, align) = arch::irqchip_spi_snapshot_layout::<C>(irq_count);
            if bytes != 0 {
                let storage = allocate::<u8>(memblock, bytes as u64, align as u64);
                k.power.spi_save = slice::from_raw_parts_mut(storage, bytes);
            }
        }

        let (bytes, align) = const { AsidTable::storage_layout::<C>() };
        let asids = allocate::<u8>(memblock, bytes, align);
        k.vm.asids = AsidTable::from_storage::<C>(asids);
        let pool = allocate::<AsidPool>(memblock, u64::SZ_4K, u64::SZ_4K);
        k.vm.asids.register_initial::<C>(pool, ROOT_ASID, arch::phys_to_virt_ptr(pages.pgd));
        let empty = allocate::<u8>(memblock, u64::SZ_4K, u64::SZ_4K);
        k.vm.empty_mmu = arch::mmu_value(arch::virt_to_phys(empty as u64), 0);
        let tcb_physical =
            memblock.alloc(size_of::<Tcb>() as u64, align_of::<Tcb>() as u64).unwrap();
        let tcb = arch::phys_to_virt_ptr::<Tcb>(tcb_physical);
        tcb.write(Tcb::new());
        let fp = allocate::<FpContext>(
            memblock,
            size_of::<FpContext>() as u64,
            align_of::<FpContext>() as u64,
        );
        FpContext::bind(fp, tcb).unwrap();
        let sc = allocate::<SchedContext>(memblock, ROOT_SC_BYTES, ROOT_SC_BYTES);
        sc.write(SchedContext::new(sc.add(1).cast::<Refill>(), 4));
        (*tcb).sc = sc;
        (*sc).owner = tcb;
        (*tcb).state = ThreadState::Runnable;
        (*tcb).priority = 128;
        (*tcb).mcp = u8::MAX;
        let stack_base = boot.root_task.stack.base;
        let mappings = MappingSlots::new(&pages, stack_base);
        let (cnode, radix) = root_cnode(memblock, &pages, &mappings, tcb, sc, pool);
        mappings.install(&pages, stack_base, cnode);
        let frame = FrameCap::unchecked_from((*tcb).cap(TcbSlot::IpcBuffer));
        (*tcb).ipcbuf = frame.ipc_buffer_at(pages.ipc_address);
        let info_address =
            publish_regions::<C>(memblock, boot, &pages, &mappings, cnode, radix, spis);
        (*tcb).frame = TrapFrame::root(boot.root_task.entry, info_address);
        arch::install_root_mmu::<C>(pages.pgd);
        k.context.active_mmu = arch::mmu_value(pages.pgd, ROOT_ASID);
        let now = arch::counter();
        let budget = Tick::from((u64::from(C::COUNTER_FREQUENCY_HZ) / 100).max(1));
        (*sc).refills.configure(now, budget, Tick::ZERO, 4, false, false);
        tcb
    };
    // SAFETY: 内核状态的独占借用已结束，根线程和返回现场均已就绪。
    unsafe { arch::begin::<C>(tcb) }
}

#[cfg(test)]
mod tests {
    use moa_sizes::Sizes;
    use moa_uapi::{BootMemoryKind, PhysRange};

    use super::{Memblock, bootinfo_offset, memory_regions};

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
}
