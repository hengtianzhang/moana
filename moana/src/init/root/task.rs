// SPDX-License-Identifier: Apache-2.0
//! 创建根任务的线程、地址空间记录和调度上下文。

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

/// 发布根任务启动信息所需的本核私有数据。
pub(crate) struct RootTask {
    thread: *mut Tcb,
    cnode: *mut CapabilitySlot,
    stack_page: PhysAddr,
    stack_top: u64,
    entry: u64,
    info: RootBootInfo,
}

/// 分配根线程及初始能力，安装根任务页表。
///
/// # Safety
/// 内核运行期状态和线性映射须已就绪，本核须独占内核状态和分配器。
/// 加载器交接的信息须保持有效，根任务的镜像须已预留。
#[moa_sec_macros::init]
pub(crate) unsafe fn prepare_root<C: KernelConfig>(
    memblock: &mut Memblock,
    boot: &BootInfo,
) -> Result<RootTask> {
    // SAFETY: 本核独占分配器，分配出的对象在移交根线程前保持有效。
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
        // 周期零表示时间片轮转，时间片耗尽后立即补充预算。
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

/// 发放初始 Untyped，写入根线程的启动信息和入口现场。
///
/// # Safety
/// 空闲内存布局已确定，本核独占根线程、根 `CNode` 和栈页。
#[moa_sec_macros::init]
pub(crate) unsafe fn init_root<C: KernelConfig>(
    task: &mut RootTask,
    memblock: &Memblock,
) -> *mut Tcb {
    // SAFETY: 根任务对象及栈页仍由本核保留，根线程尚未开始执行。
    unsafe {
        let offset = publish_regions::<C>(memblock, task.stack_page, task.cnode, &mut task.info);
        let info_address = task.stack_top - u64::SZ_4K + offset;
        assert!(info_address > task.info.stack_base);
        (*task.thread).frame = TrapFrame::root(task.entry, info_address);
    }
    task.thread
}
