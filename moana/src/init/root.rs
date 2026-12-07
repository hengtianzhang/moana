// SPDX-License-Identifier: Apache-2.0
//! 从本核 memblock 建立首个线程、调度上下文和初始能力。
use core::{ptr, slice};

use moa_boot::{BootCpu, BootInfo};
use moa_sizes::Sizes;
use moa_sync::FakeLock;
use moa_uapi::{
    BootMemory, BootMemoryKind, BootSlots, BootTable, CapData, CapRights, InitialCap, IpcBuffer,
    PhysRange, RootBootInfo,
};

use super::paging::RootPages;
use super::{boot, paging};
use crate::arch::{self, RAM_VIRT_BASE, TrapFrame};
use crate::config;
use crate::config::KernelConfig;
use crate::init::Memblock;
use crate::kernel::{CapabilityKind, CapabilitySlot, KERNEL, KernelState, RawCap};
use crate::object::{
    AsidPool, AsidPoolEntry, FpContext, FrameCap, IrqState, Mapping, Refill, SchedulingContext,
    Tcb, TcbCap, TcbSlot, ThreadState, UntypedRegion,
};

#[moa_sec_macros::init]
fn memory_regions(
    memblock: &Memblock,
    mut visit: impl FnMut(usize, &PhysRange, BootMemoryKind),
) -> usize {
    let mut count = 0;
    let mut region = |range: &PhysRange, kind| {
        let start = moa_align::align_up(range.start.value(), u64::SZ_4K);
        let limit = if kind == BootMemoryKind::Device { 1 << 48 } else { u64::SZ_64T };
        let end = moa_align::align_down(range.end.value().min(limit), u64::SZ_4K);
        if start < end {
            visit(count, &PhysRange::new(start, end), kind);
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
    (ROOT_SC_BYTES - size_of::<SchedulingContext>() as u64) / size_of::<Refill>() as u64;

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
            pages.visit_mappings(|_, address, table| {
                if table {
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
            pages.visit_mappings(|physical, address, table| {
                let mapping = Mapping::new(ROOT_ASID, address);
                let (slot, cap) = if table {
                    let cap = RawCap::new(
                        CapabilityKind::PageTable,
                        arch::phys_to_virt(physical),
                        mapping.value(),
                        CapRights::ALL,
                        12,
                        false,
                    );
                    (&mut tables, cap)
                } else if address == pages.ipc_address {
                    // IPC buffer 页已经占用固定能力槽。
                    return;
                } else {
                    let slot = if address >= stack_base { &mut stack } else { &mut image };
                    let cap =
                        FrameCap::new_frame(physical.value(), mapping, CapRights::ALL, 12, false);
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

#[moa_sec_macros::init]
unsafe fn root_cnode(
    memblock: &mut Memblock,
    pages: &RootPages,
    mappings: &MappingSlots,
    tcb: *mut Tcb,
    sc: *mut SchedulingContext,
    pool: *mut AsidPool,
) -> (*mut CapabilitySlot, u8) {
    // SAFETY: 传入的对象来自本核独占启动分配，目标槽刚刚清零。
    unsafe {
        let first_slot = mappings.page_tables.end;
        // 分配根 CNode 和内核区间表各可能分割一个区间，另留用户槽。
        let grants = memory_regions(memblock, |_, _, _| {}) + 2;
        let slots = (arch::word_to_usize(first_slot) + grants + 256).next_power_of_two();
        let bytes = (slots * size_of::<CapabilitySlot>()) as u64;
        let cnode = allocate::<CapabilitySlot>(memblock, bytes, bytes);
        let radix = moa_align::floor_log2(slots).truncate();
        let root_cap = RawCap::new(
            CapabilityKind::CNode,
            cnode as u64,
            CapData::cnode(0, 64 - u64::from(radix)).value(),
            CapRights::ALL,
            radix,
            false,
        );
        cnode
            .add(arch::word_to_usize(InitialCap::RootCNode.value()))
            .write(CapabilitySlot::new(root_cap));
        for (slot, cap) in [
            (InitialCap::RootTcb, TcbCap::new_tcb(tcb).into_raw()),
            (
                InitialCap::IpcBufferFrame,
                FrameCap::new_frame(
                    pages.ipc_page.value(),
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
        for (slot, kind, address, data, bits) in [
            (InitialCap::RootFpContext, CapabilityKind::FpContext, (*tcb).fp as u64, 0, 0),
            (
                InitialCap::RootVSpace,
                CapabilityKind::VSpace,
                arch::phys_to_virt(pages.pgd),
                Mapping::new(ROOT_ASID, 0).value(),
                12,
            ),
            (
                InitialCap::RootSchedContext,
                CapabilityKind::SchedulingContext,
                sc as u64,
                ROOT_SC_CAPACITY,
                0,
            ),
            (InitialCap::SchedControl, CapabilityKind::SchedulingControl, 0, 0, 0),
            (InitialCap::IrqControl, CapabilityKind::IrqControl, 0, 0, 0),
            (InitialCap::AsidControl, CapabilityKind::AsidControl, 0, 0, 0),
            (InitialCap::AsidPool, CapabilityKind::AsidPool, pool as u64, 0, 12),
            (InitialCap::DomainControl, CapabilityKind::DomainControl, 0, 0, 0),
            (InitialCap::PowerControl, CapabilityKind::PowerControl, 0, 0, 0),
        ] {
            cnode.add(arch::word_to_usize(slot.value())).write(CapabilitySlot::new(RawCap::new(
                kind,
                address,
                data,
                CapRights::ALL,
                bits,
                false,
            )));
        }
        for (slot, dest) in [
            (InitialCap::RootCNode, &raw mut (*tcb).slots[TcbSlot::CSpace.value()]),
            (InitialCap::RootVSpace, &raw mut (*tcb).slots[TcbSlot::VSpace.value()]),
            (InitialCap::IpcBufferFrame, &raw mut (*tcb).slots[TcbSlot::IpcBuffer.value()]),
        ] {
            let source = cnode.add(arch::word_to_usize(slot.value()));
            let cap = KernelState::derive_cap::<RAM_VIRT_BASE>(source, &(*source).cap).unwrap();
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
    memblock: &mut Memblock,
    boot: &BootInfo,
    pages: &RootPages,
    mappings: &MappingSlots,
    cnode: *mut CapabilitySlot,
    radix: u8,
    spis: &[u16],
) -> u64 {
    // 内核独占区间表，用户可写的启动信息只持有副本。分配此表最多新分割一个区间。
    let capacity = memory_regions(memblock, |_, _, _| {}) + 1;
    // SAFETY: 该表常驻本核私有 RAM，交接给用户的每段内存占一项。
    let bounds = unsafe {
        allocate::<UntypedRegion>(
            memblock,
            (capacity * size_of::<UntypedRegion>()) as u64,
            align_of::<UntypedRegion>() as u64,
        )
    };
    let regions = memory_regions(memblock, |_, _, _| {});
    let bytes = size_of::<RootBootInfo>() + regions * size_of::<BootMemory>() + size_of_val(spis);
    let offset = bootinfo_offset(bytes).unwrap() as u64;
    let info_address = boot.root_task.stack.top - u64::SZ_4K + offset;
    assert!(info_address > boot.root_task.stack.base);
    // SAFETY: 此后不再分配。已按最终表项数检查容量，最高栈页由本核独占写入。
    unsafe {
        let info = (arch::phys_to_virt(pages.stack_page) + offset) as *mut RootBootInfo;
        let records = info.add(1).cast::<BootMemory>();
        let mut next = mappings.page_tables.end;
        memory_regions(memblock, |index, range, kind| {
            let descriptor = bounds.add(index);
            descriptor.write(UntypedRegion::new(*range));
            records.add(index).write(BootMemory { range: *range, slot: next, kind });
            let capability_kind = if kind == BootMemoryKind::Shared {
                CapabilityKind::SharedUntyped
            } else {
                CapabilityKind::Untyped
            };
            assert!(next < 1 << radix);
            cnode.add(arch::word_to_usize(next)).write(CapabilitySlot::new(RawCap::new(
                capability_kind,
                descriptor as u64,
                0,
                CapRights::ALL,
                0,
                kind == BootMemoryKind::Device,
            )));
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
    unsafe {
        let pages = paging::init_root_vspace(memblock, boot).unwrap();
        paging::init_paging::<C>(memblock, image).unwrap();
        let mut k = KERNEL.fake_lock();

        #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
        {
            k.power.resume.idmap = boot.idmap_pgd.value();
        }

        // 在启动信息可回收前，将拓扑复制到本核的常驻 RAM。
        let bytes = size_of_val(cpus) as u64;
        let storage = memblock.alloc(bytes, align_of::<BootCpu>() as u64).unwrap();
        let dest = arch::phys_to_virt(storage) as *mut BootCpu;
        dest.copy_from_nonoverlapping(cpus.as_ptr(), cpus.len());
        let cpus = slice::from_raw_parts(dest, cpus.len());
        k.topology.cpus = cpus;
        let ranges = memblock.memory().regions();
        let count = ranges.len();
        let bytes = size_of_val(ranges) as u64;
        let storage = memblock.alloc(bytes, align_of::<PhysRange>() as u64).unwrap();
        let dest = slice::from_raw_parts_mut(arch::phys_to_virt(storage) as *mut PhysRange, count);
        dest.copy_from_slice(memblock.memory().regions());
        k.topology.private_ram = dest;

        let irq_count = C::IRQCHIP.irq_count() as usize;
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
            assert!((32..irq_count).contains(&irq));
            routes[irq / 32] |= 1 << (irq % 32);
        }
        k.irq.routed_spis = routes;

        #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
        {
            use crate::arch::SpiBank;
            let irqchip_data = boot::boot_table::<u8>(boot, boot.irqchip_data);
            let cpuid = k.topology.cpuid;
            k.irq.gic.bind::<C>(cpus, cpuid, irqchip_data);
            if C::DEEP_SLEEP.is_some_and(|state| state.save_distributor) {
                let count = (C::IRQCHIP.irq_count() as usize).div_ceil(32) - 1;
                if count != 0 {
                    let banks = allocate::<SpiBank>(
                        memblock,
                        (count * size_of::<SpiBank>()) as u64,
                        align_of::<SpiBank>() as u64,
                    );
                    k.power.spi_save = slice::from_raw_parts_mut(banks, count);
                }
            }
        }

        let pool = allocate::<AsidPool>(memblock, u64::SZ_4K, u64::SZ_4K);
        let pgd = arch::phys_to_virt(pages.pgd) as *mut u64;
        (*pool).roots[usize::from(ROOT_ASID)] = pgd;
        k.vm.asid_pools[0] = AsidPoolEntry { pool, initialized: usize::from(ROOT_ASID) + 1 };
        let empty = allocate::<u8>(memblock, u64::SZ_4K, u64::SZ_4K);
        k.vm.empty_root = empty as u64 - RAM_VIRT_BASE;
        let tcb = allocate::<Tcb>(memblock, size_of::<Tcb>() as u64, align_of::<Tcb>() as u64);
        tcb.write(Tcb::STOPPED);
        let fp = allocate::<FpContext>(
            memblock,
            size_of::<FpContext>() as u64,
            align_of::<FpContext>() as u64,
        );
        FpContext::bind(fp, tcb).unwrap();
        let sc = allocate::<SchedulingContext>(memblock, ROOT_SC_BYTES, ROOT_SC_BYTES);
        sc.write(SchedulingContext::new(sc.add(1).cast::<Refill>(), 4));
        (*tcb).sc = sc;
        (*sc).owner = tcb;
        (*tcb).state = ThreadState::Runnable;
        (*tcb).priority = 128;
        (*tcb).mcp = u8::MAX;
        let stack_base = boot.root_task.stack.base;
        let mappings = MappingSlots::new(&pages, stack_base);
        let (cnode, radix) = root_cnode(memblock, &pages, &mappings, tcb, sc, pool);
        mappings.install(&pages, stack_base, cnode);
        (*tcb).set_buffer_address(pages.ipc_address, RAM_VIRT_BASE);
        let info_address =
            publish_regions::<C>(memblock, boot, &pages, &mappings, cnode, radix, spis);
        (*tcb).frame = TrapFrame::root(boot.root_task.entry, info_address);
        arch::install_root_ttbr0::<C>(pages.pgd);
        k.context.active_ttbr0 = arch::ttbr0_value(pages.pgd.value(), ROOT_ASID);
        let now = arch::counter();
        let budget = (u64::from(C::COUNTER_FREQUENCY_HZ) / 100).max(1);
        (*sc).configure_refills(now, budget, 0, 4, false);
        FakeLock::fake_unlock(k);
        arch::begin::<C>(tcb)
    }
}

#[cfg(test)]
mod tests {
    use moa_sizes::Sizes;

    use super::bootinfo_offset;

    #[test]
    fn bootinfo_fits_in_top_stack_page_or_is_rejected() {
        let capacity = usize::SZ_4K;
        assert_eq!(bootinfo_offset(capacity + 1), None);
        assert_eq!(bootinfo_offset(capacity), Some(0));
        assert_eq!(bootinfo_offset(capacity - 15), Some(0));
        assert_eq!(bootinfo_offset(capacity - 16), Some(16));
    }
}
