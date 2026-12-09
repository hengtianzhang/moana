// SPDX-License-Identifier: Apache-2.0
//! 创建根任务的线程、地址空间记录和调度上下文。

use moa_boot::BootInfo;
use moa_sizes::Sizes;
use moa_time::Tick;

use super::bootinfo::publish_regions;
use super::cap::{MappingSlots, ROOT_ASID, ROOT_SC_BYTES, root_cnode};
use crate::arch::{self, TrapFrame};
use crate::config::KernelConfig;
use crate::init::memblock::{Memblock, allocate};
use crate::init::paging::RootPages;
use crate::kernel::KernelState;
use crate::object::{
    AsidPool, AsidTable, FpContext, FrameCap, Refill, SchedContext, Tcb, TcbSlot, ThreadState,
};

/// # Safety
/// 内核线性映射已安装，加载器交接的信息及根任务的页表须保持有效。
#[moa_sec_macros::init]
pub(crate) unsafe fn create<C: KernelConfig>(
    k: &mut KernelState,
    memblock: &mut Memblock,
    boot: &BootInfo,
    pages: &RootPages,
    spis: &[u16],
) -> *mut Tcb {
    // SAFETY: 本核独占分配器，分配出的对象在移交根线程前保持有效。
    unsafe {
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
        let mappings = MappingSlots::new(pages, stack_base);
        let (cnode, radix) = root_cnode(memblock, pages, &mappings, tcb, sc, pool);
        mappings.install(pages, stack_base, cnode);
        let frame = FrameCap::unchecked_from((*tcb).cap(TcbSlot::IpcBuffer));
        (*tcb).ipcbuf = frame.ipc_buffer_at(pages.ipc_address);
        let info_address =
            publish_regions::<C>(memblock, boot, pages, &mappings, cnode, radix, spis);
        (*tcb).frame = TrapFrame::root(boot.root_task.entry, info_address);
        arch::install_root_mmu::<C>(pages.pgd);
        k.context.active_mmu = arch::mmu_value(pages.pgd, ROOT_ASID);
        let now = arch::counter();
        let budget = Tick::from((u64::from(C::COUNTER_FREQUENCY_HZ) / 100).max(1));
        (*sc).refills.configure(now, budget, Tick::ZERO, 4, false, false);
        tcb
    }
}
