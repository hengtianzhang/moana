// SPDX-License-Identifier: Apache-2.0
//! 建立内核内存窗口和掉电恢复使用的恒等映射。

use moa_boot::{BootInfo, IrqchipConfig, KernelBootStatus, PMD_SIZE, Result};
use moa_uapi::PhysAddr;

use super::builder::{IdentityMapping, PageTables, alloc_table};
use crate::arch::{
    self, DEVICE_VIRT_BASE, DEVICE_WINDOW_SIZE, Descriptor, RAM_VIRT_BASE, RAM_WINDOW_SIZE,
};
use crate::config::KernelConfig;
use crate::init::layout;
use crate::init::memblock::Memblock;
use crate::kernel::KERNEL;

/// 多核启动或配置深度休眠时，建立恢复恒等映射并记录本核的恢复配置。
///
/// # Safety
/// 内核页表和 RAM 窗口须已安装，当前核独占内核状态和 memblock。
#[moa_sec_macros::init]
pub(crate) unsafe fn init_resume_idmap<C: KernelConfig>(
    memblock: &mut Memblock,
    bootinfo: &BootInfo,
) -> Result<()> {
    if bootinfo.cpus.count <= 1 && C::SUSPEND.deep.is_none() {
        return Ok(());
    }

    let text = layout::kernel_text(bootinfo);
    // SAFETY: RAM 窗口覆盖分配页，页表由本核独占。
    let pgd = unsafe { alloc_table::<C>(memblock)? };
    let mut tables = PageTables::<C>::new(pgd, memblock);
    // 恢复入口打开 MMU 后只在恒等地址取指，随即跳到常驻 TTBR1。
    tables.map_blocks::<PMD_SIZE>(&text, 0, Descriptor::KERNEL_BLOCK)?;
    // SAFETY: 本核独占内核状态，恢复配置以已安装的内核页表为基础。
    unsafe { KERNEL.fake_lock().power.resume.init::<C>(pgd) };
    Ok(())
}

/// 从 memblock 分配本核页表，三个窗口建好后安装一次 PGD。
///
/// # Safety
/// 私有 RAM 已恒等映射，所有在用物理页已预留。
/// `bootinfo` 须位于当前镜像窗口，调用期间须屏蔽异常。
#[moa_sec_macros::init]
pub(crate) unsafe fn init_paging<C: KernelConfig>(
    memblock: &mut Memblock,
    bootinfo: &BootInfo,
) -> Result<()> {
    let image = layout::kernel_image(bootinfo);
    let offset = layout::kernel_offset(bootinfo);
    if image.end.value() + offset > DEVICE_VIRT_BASE {
        return Err(KernelBootStatus::MEMBLOCK_FAILED);
    }
    // SAFETY: 启动入口保证新分配的私有页可以通过 TTBR0 独占写入。
    let pgd = unsafe { alloc_table::<IdentityMapping>(memblock)? };
    let mut tables = PageTables::<IdentityMapping>::new(pgd, memblock);
    let boot = layout::bootinfo_range(bootinfo);
    tables.map_blocks::<PMD_SIZE>(&boot, offset, Descriptor::KERNEL_BLOCK)?;
    tables.map_blocks::<PMD_SIZE>(&image, offset, Descriptor::KERNEL_BLOCK)?;

    let base = C::PHYS_BASE.value();
    let ram_offset = RAM_VIRT_BASE - base;
    let ram_end = PhysAddr::from(base + RAM_WINDOW_SIZE);
    // 建表会再次可变借用 memblock 分配页表页，先保存本次窗口的两个边界。
    for i in 0..tables.memblock.memory().cnt() {
        let range = tables.memblock.memory().regions()[i];
        tables.map_window(&range, ram_offset, ram_end, Descriptor::RAM_BLOCK)?;
    }
    for i in 0..tables.memblock.share().cnt() {
        let range = tables.memblock.share().regions()[i];
        tables.map_window(&range, ram_offset, ram_end, Descriptor::RAM_BLOCK)?;
    }
    let app = layout::app_package_pages(&bootinfo.app_package);
    if !app.is_empty() {
        tables.map_window(&app, ram_offset, ram_end, Descriptor::RAM_BLOCK)?;
    }
    let device_offset = DEVICE_VIRT_BASE - base;
    let device_end = PhysAddr::from(base + DEVICE_WINDOW_SIZE);
    for range in arch::irqchip_mmio_ranges::<C>() {
        tables.map_window(range, device_offset, device_end, Descriptor::DEVICE_BLOCK)?;
    }

    if C::SUSPEND.deep.is_some() && matches!(C::IRQCHIP, IrqchipConfig::GicV3(_)) {
        // SAFETY: 启动配置已校验 ITS 尾表及专用区间。
        for its in unsafe { bootinfo.its() } {
            tables.map_window(&its.mmio(), device_offset, device_end, Descriptor::DEVICE_BLOCK)?;
        }
    }

    // SAFETY: 新表保持镜像内所有在用地址的翻译，且本核仍可通过 TTBR0 执行切换代码。
    unsafe { arch::install_kernel_mmu(pgd, offset) };
    Ok(())
}
