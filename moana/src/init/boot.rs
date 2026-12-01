use moa_boot::{BootInfo, KERNEL_LINK_BASE, KernelBootStatus};

use super::memory::init_memblock;
use crate::config::{KernelConfig, check_kernel_config};
use crate::halt;
use crate::kernel::KERNEL;
use crate::memblock::Memblock;
use crate::mmap::init_paging;

/// 本核的 Rust 启动入口，接收加载器通过 `x0` 传入的启动信息。
#[doc(hidden)]
#[moa_sec_macros::init]
pub(crate) extern "Rust" fn start_kernel<C: KernelConfig>(bootinfo: &BootInfo) -> ! {
    check_kernel_config::<C>(bootinfo);

    {
        // SAFETY: 本核独占启动入口，且全局状态尚未借用。
        let mut kernel = unsafe { KERNEL.fake_lock() };
        kernel.kimage_voffset = KERNEL_LINK_BASE - bootinfo.kernel_phys_base.value();
        kernel.cpuid = bootinfo.cpuid;
    }

    let mut memblock = Memblock::new();
    // SAFETY: 汇编入口传入加载器的启动信息，尾随表在初始化期间保持有效。
    let Ok(image) = (unsafe { init_memblock::<C>(&mut memblock, bootinfo) }) else {
        bootinfo.report_kernel_status(KernelBootStatus::MEMBLOCK_FAILED);
        halt::halt();
    };
    bootinfo.report_kernel_status(KernelBootStatus::ACK);

    // SAFETY: 本核独占启动页表，TTBR0 已恒等映射私有 RAM，image 覆盖当前内核和启动信息。
    unsafe { init_paging::<C>(&mut memblock, image) }.unwrap();
    halt::halt()
}
