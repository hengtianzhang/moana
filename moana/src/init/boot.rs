use core::{ptr, slice};

use moa_boot::{BootInfo, KERNEL_LINK_BASE, KernelBootStatus};
use moa_uapi::BootTable;

use super::memory::init_memblock;
use super::root;
use crate::config::{KernelConfig, check_kernel_config};
use crate::kernel::KERNEL;
use crate::memblock::Memblock;
use crate::{arch, halt};

/// 本核的 Rust 启动入口，接收加载器通过 `x0` 传入的启动信息。
#[doc(hidden)]
#[moa_sec_macros::init]
pub(crate) extern "Rust" fn start_kernel<C: KernelConfig>(bootinfo: &BootInfo) -> ! {
    check_kernel_config::<C>(bootinfo);
    if !(1..=BootInfo::MAX_DOMAINS).contains(&bootinfo.domain_count) {
        bootinfo.report_kernel_status(KernelBootStatus::INVALID_DOMAIN_COUNT);
        halt::halt();
    }

    {
        // SAFETY: 本核独占启动入口，且全局状态尚未借用。
        let mut kernel = unsafe { KERNEL.fake_lock() };
        kernel.vm.kimage_voffset = KERNEL_LINK_BASE - bootinfo.kernel_phys_base.value();
        kernel.topology.cpuid = bootinfo.cpuid as usize;
        kernel.sched.domain_count = bootinfo.domain_count;
        kernel.context.debug.slot_counts = arch::read_debug_slots();
        // SAFETY: 本核仍在 EL1 启动阶段，异常已屏蔽。
        unsafe { arch::reset_debug(kernel.context.debug.slot_counts) };
    }

    let mut memblock = Memblock::new();
    // SAFETY: 汇编入口传入加载器的启动信息，尾随表在初始化期间保持有效。
    let Ok(image) = (unsafe { init_memblock::<C>(&mut memblock, bootinfo) }) else {
        bootinfo.report_kernel_status(KernelBootStatus::MEMBLOCK_FAILED);
        halt::halt();
    };
    bootinfo.report_kernel_status(KernelBootStatus::ACK);

    // SAFETY: 启动 RAM 中所有在用区间已经登记，当前核独占页表和根任务对象。
    unsafe { root::start::<C>(&mut memblock, bootinfo, &image) }
}

/// 调用方须保证描述符属于该启动块，且表项在借用期间可按 T 读取。
#[moa_sec_macros::init]
pub(super) unsafe fn boot_table<T>(info: &BootInfo, table: BootTable) -> &[T] {
    let address = ptr::from_ref(info).addr() + table.offset as usize;
    // SAFETY: 加载器按对应表项的类型对齐并初始化完整尾表。
    unsafe { slice::from_raw_parts(ptr::with_exposed_provenance(address), table.count as usize) }
}
