// SPDX-License-Identifier: Apache-2.0
//! 从本核 memblock 建立首个线程、调度上下文和初始能力。
use core::{ptr, slice};

use moa_align::{align_down, align_up, floor_log2};
use moa_boot::{BootCpu, BootInfo};
use moa_sizes::Sizes;
use moa_sync::FakeLock;
use moa_uapi::{
    BootMemory, BootMemoryKind, BootTable, CapData, CapRights, InitialCap, IpcBuffer, PhysRange,
    RootBootInfo,
};

use super::boot::boot_table;
use crate::arch::{self, TrapFrame};
use crate::config::{KernelConfig, user_hwcap};
use crate::kernel::KERNEL;
use crate::memblock::Memblock;
use crate::mmap::{RAM_VIRT_BASE, RootPages, init_paging, init_root_vspace, phys_to_virt};
use crate::syscall::{
    AsidPool, AsidPoolEntry, Capability, CapabilityKind, CapabilitySlot, FpContext, KernelEntry,
    Mapping, Refill, SchedulingContext, Tcb, TcbSlot, ThreadState, UntypedRegion,
};

#[moa_sec_macros::init]
fn memory_regions(
    memblock: &Memblock,
    mut visit: impl FnMut(usize, &PhysRange, BootMemoryKind),
) -> usize {
    let mut count = 0;
    let mut region = |range: &PhysRange, kind| {
        let start = align_up(range.start.value(), u64::SZ_4K);
        let limit = if kind == BootMemoryKind::Device { 1 << 48 } else { u64::SZ_64T };
        let end = align_down(range.end.value().min(limit), u64::SZ_4K);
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

const FIRST_UNTYPED: u64 = InitialCap::ALL.last().unwrap().value() + 1;

/// 为启动对象分配清零且满足其类型对齐的物理存储。
#[moa_sec_macros::init]
unsafe fn allocate<T>(memblock: &mut Memblock, bytes: u64, align: u64) -> *mut T {
    let pa = memblock.alloc(bytes, align.max(align_of::<T>() as u64)).unwrap();
    let address = phys_to_virt(pa);
    // SAFETY: 调用方已安装 RAM 窗口，本核独占 memblock 分配的字节。
    unsafe {
        ptr::write_bytes(address as *mut u8, 0, usize::try_from(bytes).unwrap());
    }
    address as *mut T
}

#[moa_sec_macros::init]
unsafe fn root_cnode<C: KernelConfig>(
    memblock: &mut Memblock,
    pages: &RootPages,
    tcb: *mut Tcb,
    sc: *mut SchedulingContext,
    pool: *mut AsidPool,
) -> (*mut CapabilitySlot, u8) {
    // SAFETY: 传入的对象来自本核独占启动分配，目标槽刚刚清零。
    unsafe {
        let first_slot = FIRST_UNTYPED;
        // 分配根 CNode 和内核区间表各可能分割一个区间，另留用户槽。
        let grants = memory_regions(memblock, |_, _, _| {}) + 2;
        let slots = (usize::try_from(first_slot).unwrap() + grants + 256).next_power_of_two();
        let bytes = (slots * size_of::<CapabilitySlot>()) as u64;
        let cnode = allocate::<CapabilitySlot>(memblock, bytes, bytes);
        let radix = u8::try_from(floor_log2(slots)).unwrap();
        let root_cap = Capability::new(
            CapabilityKind::CNode,
            cnode as u64,
            CapData::cnode(0, 64 - u64::from(radix)).value(),
            CapRights::ALL,
            radix,
            false,
        );
        cnode
            .add(usize::try_from(InitialCap::RootCNode.value()).unwrap())
            .write(CapabilitySlot::new(root_cap));
        for (slot, kind, address, data, bits) in [
            (InitialCap::RootFpContext, CapabilityKind::FpContext, (*tcb).fp as u64, 0, 0),
            (InitialCap::RootTcb, CapabilityKind::Tcb, tcb as u64, 0, 0),
            (
                InitialCap::RootVSpace,
                CapabilityKind::VSpace,
                phys_to_virt(pages.pgd),
                Mapping::new(1, 0).value(),
                12,
            ),
            (InitialCap::RootSchedContext, CapabilityKind::SchedulingContext, sc as u64, 0, 8),
            (InitialCap::SchedControl, CapabilityKind::SchedulingControl, 0, 0, 0),
            (InitialCap::IrqControl, CapabilityKind::IrqControl, 0, 0, 0),
            (InitialCap::AsidControl, CapabilityKind::AsidControl, 0, 0, 0),
            (InitialCap::AsidPool, CapabilityKind::AsidPool, pool as u64, 0, 12),
            (InitialCap::DomainSet, CapabilityKind::DomainControl, 0, 0, 0),
            (InitialCap::PowerManage, CapabilityKind::PowerManage, 0, 0, 0),
            (
                InitialCap::IpcBufferFrame,
                CapabilityKind::Frame,
                pages.ipc_page.value(),
                Mapping::new(1, pages.ipc_address).value(),
                12,
            ),
        ] {
            cnode.add(usize::try_from(slot.value()).unwrap()).write(CapabilitySlot::new(
                Capability::new(kind, address, data, CapRights::ALL, bits, false),
            ));
        }
        for (slot, dest) in [
            (InitialCap::RootCNode, &raw mut (*tcb).slots[TcbSlot::CSpace.value()]),
            (InitialCap::RootVSpace, &raw mut (*tcb).slots[TcbSlot::VSpace.value()]),
            (InitialCap::IpcBufferFrame, &raw mut (*tcb).slots[TcbSlot::IpcBuffer.value()]),
        ] {
            let source = cnode.add(usize::try_from(slot.value()).unwrap());
            let cap = KernelEntry::<C>::derive_cap(source, &(*source).cap).unwrap();
            KernelEntry::<C>::insert_cap(source, dest, cap);
        }

        (cnode, radix)
    }
}

/// 从栈区上界向下紧排启动信息，保持初始 SP 对齐。
#[moa_sec_macros::init]
fn bootinfo_offset(bytes: usize) -> Option<usize> {
    Some(align_down(usize::SZ_4K.checked_sub(bytes)?, usize::SZ_16))
}

#[moa_sec_macros::init]
unsafe fn publish_regions<C: KernelConfig>(
    memblock: &mut Memblock,
    boot: &BootInfo,
    pages: &RootPages,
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
        let info = (phys_to_virt(pages.stack_page) + offset) as *mut RootBootInfo;
        let records = info.add(1).cast::<BootMemory>();
        let mut next = FIRST_UNTYPED;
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
            cnode.add(usize::try_from(next).unwrap()).write(CapabilitySlot::new(Capability::new(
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
                offset: u32::try_from(records.addr() - info.addr()).unwrap(),
                count: u32::try_from(regions).unwrap(),
            },
            spi_intids: BootTable {
                offset: u32::try_from(spi.addr() - info.addr()).unwrap(),
                count: u32::try_from(spis.len()).unwrap(),
            },
            cpu_count: u64::from(boot.cpus.count),
            app_package: boot.app_package,
            dma_cache_alignment: C::DMA_CACHE_ALIGNMENT,
            hwcap: const { user_hwcap(&C::CPU_CAP) },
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
    let cpus = unsafe { boot_table::<BootCpu>(boot, boot.cpus) };
    let spis = unsafe { boot_table::<u16>(boot, boot.spi_intids) };
    unsafe {
        let pages = init_root_vspace(memblock, boot).unwrap();
        init_paging::<C>(memblock, image).unwrap();
        let mut k = KERNEL.fake_lock();

        #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
        {
            k.power.resume.idmap = boot.idmap_pgd.value();
        }

        // 在启动信息可回收前，将拓扑复制到本核的常驻 RAM。
        let bytes = size_of_val(cpus) as u64;
        let storage = memblock.alloc(bytes, align_of::<BootCpu>() as u64).unwrap();
        let dest = phys_to_virt(storage) as *mut BootCpu;
        dest.copy_from_nonoverlapping(cpus.as_ptr(), cpus.len());
        let cpus = slice::from_raw_parts(dest, cpus.len());
        k.topology.cpus = cpus;
        #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
        {
            use crate::arch::SpiBank;
            let irqchip_data = boot_table::<u8>(boot, boot.irqchip_data);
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
        let pgd = phys_to_virt(pages.pgd) as *mut u64;
        (*pool).roots[1] = pgd;
        k.vm.asid_pools[0] = AsidPoolEntry { pool, initialized: 2 };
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
        let sc = allocate::<SchedulingContext>(memblock, u64::SZ_256, u64::SZ_256);
        sc.write(SchedulingContext::new(sc.add(1).cast::<Refill>(), 4));
        (*tcb).sc = sc;
        (*sc).owner = tcb;
        (*tcb).state = ThreadState::Runnable;
        (*tcb).priority = 128;
        (*tcb).mcp = u8::MAX;
        let (cnode, radix) = root_cnode::<C>(memblock, &pages, tcb, sc, pool);
        (*tcb).set_buffer_address(pages.ipc_address, RAM_VIRT_BASE);
        let info_address = publish_regions::<C>(memblock, boot, &pages, cnode, radix, spis);
        (*tcb).frame = TrapFrame::root(boot.root_task.entry, info_address);
        arch::install_root_ttbr0::<C>(pages.pgd);
        k.context.active_ttbr0 = arch::ttbr0_value(pages.pgd.value(), 1);
        let now = arch::counter();
        (*sc).configure_refills(now, (C::COUNTER_FREQUENCY_HZ / 100).max(1), 0, 4, false);
        FakeLock::fake_unlock(k);
        arch::begin::<C>(tcb, spis)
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
