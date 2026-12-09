// SPDX-License-Identifier: Apache-2.0
//! 建立内核内存窗口和掉电恢复使用的恒等映射。

use moa_boot::PMD_SIZE;
use moa_uapi::{PhysAddr, PhysRange};

use super::builder::{PageTables, alloc_table};
use crate::arch::{self, DEVICE_VIRT_BASE, Descriptor, RAM_VIRT_BASE};
use crate::config::KernelConfig;
use crate::init::memblock::{MemBlockError, Memblock, Result};

/// 从 memblock 建立电源恢复用的恒等映射。
///
/// # Safety
/// 启动恒等映射须覆盖分配器返回的物理页，内核镜像地址偏移须已初始化。
#[moa_sec_macros::init]
pub(crate) unsafe fn init_resume_idmap(memblock: &mut Memblock) -> Result<PhysAddr> {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            unsafe extern "C" {
                static __text_start: u8;
                static __text_end: u8;
            }
            let text = PhysRange {
                start: arch::kernel_to_phys((&raw const __text_start).addr() as u64),
                end: arch::kernel_to_phys((&raw const __text_end).addr() as u64),
            };
            // SAFETY: 启动恒等映射覆盖分配页，页表由本核独占。
            let pgd = unsafe { alloc_table(memblock)? };
            let mut tables = PageTables { pgd, memblock };
            // 恢复入口打开 MMU 后只在恒等地址取指，随即跳到常驻 TTBR1。
            tables.map_blocks::<PMD_SIZE>(&text, 0, Descriptor::KERNEL_BLOCK)?;
            Ok(pgd)
        }
        _ => { let _ = memblock; unreachable!() }
    }
}

/// 从 memblock 分配本核页表，三个窗口建好后安装一次 PGD。
///
/// # Safety
/// 私有 RAM 已恒等映射，所有在用物理页已预留。
/// `image` 须覆盖当前代码、栈、异常向量及 `BootInfo`，
/// 并与当前镜像映射具有相同的虚实地址偏移。调用期间须屏蔽异常。
#[moa_sec_macros::init]
pub(crate) unsafe fn init_paging<C: KernelConfig>(
    memblock: &mut Memblock,
    image: &PhysRange,
) -> Result<()> {
    if arch::phys_to_kernel(image.end) > DEVICE_VIRT_BASE {
        return Err(MemBlockError::InvalidRange);
    }
    // SAFETY: 启动入口保证新分配的私有页可以通过 TTBR0 独占写入。
    let pgd = unsafe { alloc_table(memblock)? };
    let mut tables = PageTables { pgd, memblock };
    let offset = arch::phys_to_kernel(image.start) - image.start.value();
    tables.map_blocks::<PMD_SIZE>(image, offset, Descriptor::KERNEL_BLOCK)?;

    // 建表会再次可变借用 memblock 分配页表页，先保存本次窗口的两个边界。
    for i in 0..tables.memblock.memory().cnt() {
        let range = tables.memblock.memory().regions()[i];
        tables.map_window(&range, RAM_VIRT_BASE, Descriptor::RAM_BLOCK)?;
    }
    for i in 0..tables.memblock.share().cnt() {
        let range = tables.memblock.share().regions()[i];
        tables.map_window(&range, RAM_VIRT_BASE, Descriptor::RAM_BLOCK)?;
    }
    for range in arch::irqchip_mmio_ranges::<C>() {
        tables.map_window(range, DEVICE_VIRT_BASE, Descriptor::DEVICE_BLOCK)?;
    }

    // SAFETY: 新表保持镜像内所有在用地址的翻译，且本核仍可通过 TTBR0 执行切换代码。
    unsafe { arch::install_kernel_mmu(pgd, offset) };
    Ok(())
}
