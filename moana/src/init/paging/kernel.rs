// SPDX-License-Identifier: Apache-2.0
//! Kernel memory windows and the identity mapping used on resume.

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

/// Build the identity mapping and save this core's resume state for multicore boot or deep sleep.
///
/// # Safety
///
/// The kernel page table and RAM window must be installed, and the current core must exclusively
/// hold kernel state and memblock.
#[moa_sec_macros::init]
pub(crate) unsafe fn init_resume_idmap<C: KernelConfig>(
    memblock: &mut Memblock,
    bootinfo: &BootInfo,
) -> Result<()> {
    if bootinfo.cpus.count <= 1 && C::SUSPEND.deep.is_none() {
        return Ok(());
    }

    let text = layout::kernel_text(bootinfo);
    // SAFETY: RAM window covers page allocation, and the page table is
    // exclusively owned by this core.
    let pgd = unsafe { alloc_table::<C>(memblock)? };
    let mut tables = PageTables::<C>::new(pgd, memblock);
    // After enabling the MMU, the resume stub fetches instructions through the identity mapping
    // until it branches into the resident TTBR1 mapping.
    tables.map_blocks::<PMD_SIZE>(&text, 0, Descriptor::KERNEL_BLOCK)?;
    // SAFETY: This core exclusively holds kernel state, restoring configuration based on the
    // already-installed kernel page table.
    unsafe { KERNEL.fake_lock().power.resume.init::<C>(pgd) };
    Ok(())
}

/// Allocate this core's page table from memblock. Install the PGD once after the
/// three windows are established.
///
/// # Safety
///
/// Private RAM is identity-mapped, all in-use physical pages are reserved. `bootinfo` must be
/// located within the current image window and exceptions must be disabled during invocation.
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
    // SAFETY: The startup entry ensures that newly allocated private pages can be exclusively
    // written via TTBR0.
    let pgd = unsafe { alloc_table::<IdentityMapping>(memblock)? };
    let mut tables = PageTables::<IdentityMapping>::new(pgd, memblock);
    let boot = layout::bootinfo_range(bootinfo);
    tables.map_blocks::<PMD_SIZE>(&boot, offset, Descriptor::KERNEL_BLOCK)?;
    tables.map_blocks::<PMD_SIZE>(&image, offset, Descriptor::KERNEL_BLOCK)?;

    let base = C::PHYS_BASE.value();
    let ram_offset = RAM_VIRT_BASE - base;
    let ram_end = PhysAddr::from(base + RAM_WINDOW_SIZE);
    // Table creation will re-acquire mutable borrow of memblock for page table page allocation,
    // saving the two boundary values of the current window first.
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
        // SAFETY: Boot configuration has been verified for ITS trailing
        // table and dedicated regions.
        for its in unsafe { bootinfo.its() } {
            tables.map_window(&its.mmio(), device_offset, device_end, Descriptor::DEVICE_BLOCK)?;
        }
    }

    // SAFETY: The new table maintains translations for all active addresses within the mirror, and
    // this core can still perform context switch code via TTBR0.
    unsafe { arch::install_kernel_mmu(pgd, offset) };
    Ok(())
}
