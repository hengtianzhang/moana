// SPDX-License-Identifier: Apache-2.0
//! Create the thread, address space record, and scheduling context for the root task.

use moa_boot::{BootInfo, Result};
use moa_sizes::Sizes;
use moa_time::{Tick, TimeNs, msec_to_nsec};
use moa_uapi::{PhysAddr, RootBootInfo};

use super::bootinfo::{prepare_bootinfo, publish_regions};
use super::cap::{MappingSlots, ROOT_ASID, ROOT_SC_BYTES, ROOT_SC_CAPACITY, root_cnode};
use crate::arch::{self, TrapFrame};
use crate::config::KernelConfig;
use crate::init::memblock::{Memblock, allocate};
use crate::init::paging;
use crate::kernel::{CapabilitySlot, KERNEL, KernelState};
use crate::object::{
    AsidPool, FpContext, FrameCap, Refill, SchedContext, Tcb, TcbSlot, ThreadState,
};

const ROOT_TIME_SLICE: TimeNs = TimeNs::from(msec_to_nsec(5_u64));

/// Publish this core's private data required for root task startup.
pub(crate) struct RootTask {
    thread: *mut Tcb,
    cnode: *mut CapabilitySlot,
    stack_page: PhysAddr,
    stack_top: u64,
    entry: u64,
    info: RootBootInfo,
}

/// Allocate the root thread and initial capability, and install the root task page table.
///
/// # Safety
///
/// Kernel runtime state and linear mapping must be ready. This core must exclusively hold kernel
/// state and allocator. The loader's handoff information must remain valid, and the root task's
/// image must be pre-reserved.
#[moa_sec_macros::init]
pub(crate) unsafe fn prepare_root<C: KernelConfig>(
    memblock: &mut Memblock,
    boot: &BootInfo,
) -> Result<RootTask> {
    // SAFETY: This core has exclusive access to the allocator. Allocated objects remain valid until
    // handed to the root thread.
    unsafe {
        let pages = paging::init_root_vspace::<C>(memblock, boot)?;
        let pool = allocate::<C, AsidPool>(memblock, u64::SZ_4K, u64::SZ_4K)?;
        let tcb_physical = memblock.alloc(size_of::<Tcb>() as u64, align_of::<Tcb>() as u64)?;
        let tcb = arch::phys_to_virt_ptr::<C, Tcb>(tcb_physical);
        tcb.write(Tcb::new());
        let fp = allocate::<C, FpContext>(
            memblock,
            size_of::<FpContext>() as u64,
            align_of::<FpContext>() as u64,
        )?;
        FpContext::bind(fp, tcb).unwrap();
        let sc = allocate::<C, SchedContext>(memblock, ROOT_SC_BYTES, ROOT_SC_BYTES)?;
        let capacity = arch::word_to_usize(ROOT_SC_CAPACITY);
        sc.write(SchedContext::new(sc.add(1).cast::<Refill>(), capacity));
        (*tcb).sc = sc;
        (*sc).owner = tcb;
        (*tcb).state = ThreadState::Runnable;
        (*tcb).priority = u8::MAX;
        (*tcb).mcp = u8::MAX;
        let stack_base = boot.root_task.stack.base;
        let mappings = MappingSlots::new::<C>(&pages, stack_base);
        let (cnode, radix) = root_cnode::<C>(memblock, &pages, &mappings, tcb, sc, pool)?;
        mappings.install::<C>(&pages, stack_base, cnode);
        let frame = FrameCap::unchecked_from((*tcb).cap(TcbSlot::IpcBuffer));
        (*tcb).ipcbuf = frame.ipc_buffer_at::<C>(pages.ipc_address);
        let info = {
            let mut kernel = KERNEL.fake_lock();
            let info =
                prepare_bootinfo::<C>(boot, &pages, &mappings, radix, &kernel.context.pmu.events);
            kernel.vm.asids.register_initial::<C>(
                pool,
                ROOT_ASID,
                arch::phys_to_virt_ptr::<C, _>(pages.pgd),
            );
            arch::install_root_mmu::<C>(pages.pgd);
            kernel.context.active_mmu = arch::mmu_value(pages.pgd, ROOT_ASID);
            info
        };
        let now = arch::counter();
        let budget = const {
            KernelState::tick_rate::<C>()
                .nanos_to_ticks_floor(ROOT_TIME_SLICE)
                .expect("root time slice fits in counter ticks")
        }
        .max(Tick::from(1));
        // Period zero indicates time-slice rotation. The budget is immediately replenished upon
        // time-slice exhaustion.
        (*sc).refills.configure(now, budget, Tick::ZERO, capacity, false, false);

        Ok(RootTask {
            thread: tcb,
            cnode,
            stack_page: pages.stack_page,
            stack_top: boot.root_task.stack.top,
            entry: boot.root_task.entry,
            info,
        })
    }
}

/// Distribute initial Untyped, write root thread's startup information and entry context.
///
/// # Safety
///
/// The free memory layout is known. This core has exclusive access to the root thread,
/// root `CNode` and stack pages.
#[moa_sec_macros::init]
pub(crate) unsafe fn init_root<C: KernelConfig>(
    task: &mut RootTask,
    memblock: &Memblock,
) -> *mut Tcb {
    // SAFETY: The root task object and its stack page are still retained by this core. The root
    // thread has not yet begun execution.
    unsafe {
        let offset = publish_regions::<C>(memblock, task.stack_page, task.cnode, &mut task.info);
        let info_address = task.stack_top - u64::SZ_4K + offset;
        assert!(info_address > task.info.stack_base);
        (*task.thread).frame = TrapFrame::root(task.entry, info_address);
    }
    task.thread
}
