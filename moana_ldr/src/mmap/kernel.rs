//! 内核高地址入口的 2 MiB 块映射。

use core::{ptr, slice};

use moa_align::{align_down, is_aligned};
use moa_boot::{KERNEL_WINDOW_BASE, PhysRange};
use moa_uapi::PhysAddr;

use super::descriptor::{BOOT_MM_NORMALFLAGS, DESC_CONT, DESC_TABLE};
use super::geometry::{
    ENTRIES, PAGE_SIZE, PGD_WINDOW_SIZE, PMD_BLOCK_SIZE, PMD_CONTIGUOUS_SIZE, PUD_BLOCK_SIZE,
};

// 窗口从 PUD 边界开始，PMD 内的起始索引为零。
const _: () = assert!(is_aligned(KERNEL_WINDOW_BASE, PUD_BLOCK_SIZE));
const PGD_INDEX: usize = ((KERNEL_WINDOW_BASE / PGD_WINDOW_SIZE) % ENTRIES as u64) as usize;
const PUD_INDEX: usize = ((KERNEL_WINDOW_BASE / PUD_BLOCK_SIZE) % ENTRIES as u64) as usize;

/// 为一个 CPU 建立入口 `TTBR1` 页表。
/// 从 [`KERNEL_WINDOW_BASE`] 连续映射 `mapped`，所有块均允许 `EL1` 读、写和执行。
/// 物理起点按 32 MiB 对齐时，为每组完整的 16 个块设置 `CONT`。
/// # Safety
/// `tables` 起的三页须对齐、可写、恒等映射且未启用。
/// `mapped` 须按 2 MiB 对齐并位于单个 1 GiB 虚拟窗口对应的物理范围内。
pub(crate) unsafe fn write_kernel_tables(tables: PhysAddr, mapped: PhysRange) {
    let tables = tables.value();
    let pgd = tables as *mut u64;
    let pud = (tables + PAGE_SIZE) as *mut u64;
    let pmd = (tables + 2 * PAGE_SIZE) as *mut u64;
    // SAFETY: 调用者提供三页连续、独占且对齐的可写存储，两个上级索引都在表内。
    let pmd = unsafe {
        ptr::write_bytes(pgd, 0, 3 * ENTRIES);
        pgd.add(PGD_INDEX).write((tables + PAGE_SIZE) | DESC_TABLE);
        pud.add(PUD_INDEX).write((tables + 2 * PAGE_SIZE) | DESC_TABLE);
        slice::from_raw_parts_mut(pmd, ENTRIES)
    };

    let start = mapped.start.value();
    let end = mapped.end.value();
    let contiguous_end = if is_aligned(start, PMD_CONTIGUOUS_SIZE) {
        align_down(end, PMD_CONTIGUOUS_SIZE)
    } else {
        start
    };
    let blocks = (end - start) / PMD_BLOCK_SIZE;
    for (index, entry) in pmd.iter_mut().take(blocks as usize).enumerate() {
        let paddr = start + index as u64 * PMD_BLOCK_SIZE;
        let contiguous = if paddr < contiguous_end { DESC_CONT } else { 0 };
        *entry = paddr | BOOT_MM_NORMALFLAGS | contiguous;
    }
}
