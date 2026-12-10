use core::{ptr, slice};

use moa_boot::{BootInfo, KERNEL_LINK_BASE, KernelBootStatus};
use moa_uapi::BootTable;

use super::memblock::{self, Memblock};
use super::{paging, root, state};
use crate::config::KernelConfig;
use crate::kernel::KERNEL;
use crate::{arch, config};

/// 本核的 Rust 启动入口，接收加载器通过 `x0` 传入的启动信息。
#[doc(hidden)]
#[moa_sec_macros::init]
pub(crate) extern "Rust" fn start_kernel<C: KernelConfig>(bootinfo: &BootInfo) -> ! {
    config::check_kernel_config::<C>(bootinfo);
    if !(1..=BootInfo::MAX_DOMAINS).contains(&bootinfo.domain_count) {
        bootinfo.report_kernel_status(KernelBootStatus::INVALID_DOMAIN_COUNT);
        arch::__halt();
    }

    {
        // SAFETY: 本核独占启动入口，且全局状态尚未借用。
        let mut kernel = unsafe { KERNEL.fake_lock() };
        kernel.kimage_voffset = KERNEL_LINK_BASE - bootinfo.kernel_phys_base.value();
        kernel.cpuid = bootinfo.cpuid as usize;
        kernel.context.debug.slot_counts = arch::read_debug_slots();
        // SAFETY: 本核仍在 EL1 启动阶段，异常已屏蔽。
        unsafe { kernel.context.debug.reset() };
    }

    let mut memblock = Memblock::new();
    // SAFETY: 汇编入口传入加载器的启动信息，尾随表在初始化期间保持有效。
    let Ok(image) = (unsafe { memblock::init_memblock::<C>(&mut memblock, bootinfo) }) else {
        bootinfo.report_kernel_status(KernelBootStatus::MEMBLOCK_FAILED);
        arch::__halt();
    };
    bootinfo.report_kernel_status(KernelBootStatus::ACK);

    // SAFETY: 启动 RAM 中所有在用区间已经登记，本核独占内存、页表和运行状态。
    let thread = unsafe {
        let spis = boot_table::<u16>(bootinfo, bootinfo.spi_intids);
        let pages = paging::init_root_vspace(&mut memblock, bootinfo).unwrap();
        let resume_idmap = (bootinfo.cpus.count > 1 || C::SUSPEND.deep.is_some())
            .then(|| paging::init_resume_idmap(&mut memblock).unwrap());
        paging::init_paging::<C>(&mut memblock, &image).unwrap();
        let mut kernel = KERNEL.fake_lock();
        state::init_runtime::<C>(&mut kernel, &mut memblock, bootinfo, spis);
        let thread = root::create::<C>(&mut kernel, &mut memblock, bootinfo, &pages, spis);
        if let Some(idmap) = resume_idmap {
            kernel.power.resume.init(idmap);
        }
        thread
    };
    // SAFETY: 已结束对内核状态的独占借用，根线程和返回现场均已就绪。
    unsafe { arch::begin::<C>(thread) }
}

/// 调用方须保证描述符属于该启动块，且表项在借用期间可按 T 读取。
#[moa_sec_macros::init]
pub(super) unsafe fn boot_table<T>(info: &BootInfo, table: BootTable) -> &[T] {
    let address = ptr::from_ref(info).addr() + table.offset as usize;
    // SAFETY: 加载器按对应表项的类型对齐并初始化完整尾表。
    unsafe { slice::from_raw_parts(ptr::with_exposed_provenance(address), table.count as usize) }
}
