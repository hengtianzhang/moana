//! `TTBR0` 的 1 GiB 块映射和 PUD 页数计算。

use moa_align::align_down;
use moa_boot::PhysRange;

use super::descriptor::DESC_TABLE;
use super::geometry::{ENTRIES, PAGE_SIZE, PGD_WINDOW_SIZE, PUD_BLOCK_SIZE};

/// 标记区间命中的 PGD 槽，返回新增的 PUD 页数。偏移须按 1 GiB 对齐。
pub(crate) const fn count_pud_tables(
    mut ranges: &[PhysRange],
    offset: u64,
    used: &mut [bool; ENTRIES],
) -> u64 {
    let mut count = 0;
    while let Some((range, rest)) = ranges.split_first() {
        assert!(!range.is_empty(), "cannot map an empty physical range");
        let first = range.start.value().wrapping_add(offset);
        let last = (range.end.value() - 1).wrapping_add(offset);
        assert!(last < PGD_WINDOW_SIZE * ENTRIES as u64, "PUD mapping exceeds TTBR0 address width");
        let mut slot = (first / PGD_WINDOW_SIZE) as usize;
        let last_slot = (last / PGD_WINDOW_SIZE) as usize;
        while slot <= last_slot {
            if !used[slot] {
                used[slot] = true;
                count += 1;
            }
            slot += 1;
        }
        ranges = rest;
    }
    count
}

/// 将物理区间按 1 GiB 向外对齐并映射，使用同一 PGD 的区间共享 PUD。
///
/// # Safety
/// 虚拟地址须在 48 位低地址空间内，偏移须按 1 GiB 对齐。
/// PGD 须已清零或仅包含此前建立的 PUD。所有页表须对齐、可写、独占且未启用。
/// 分配区须能容纳新增的 PUD，`clear_pud` 须清零传入的页。
pub(crate) unsafe fn map_pud_blocks(
    pgd: u64,
    ranges: &[PhysRange],
    offset: u64,
    flags: u64,
    allocated_end: &mut u64,
    clear_pud: impl Fn(u64),
) {
    for range in ranges {
        let mut phys = align_down(range.start.value(), PUD_BLOCK_SIZE);
        while phys < range.end.value() {
            let virt = phys.wrapping_add(offset);
            let root_slot = (virt / PGD_WINDOW_SIZE) as usize;
            let block_index = ((virt / PUD_BLOCK_SIZE) % ENTRIES as u64) as usize;
            // SAFETY: 虚拟地址已限于 TTBR0 范围，PGD 已清零且当前尚未启用。
            unsafe {
                let pgd_entry = (pgd as *mut u64).add(root_slot);
                let entry = pgd_entry.read();
                let pud = if entry == 0 {
                    let pud = *allocated_end;
                    *allocated_end += PAGE_SIZE;
                    clear_pud(pud);
                    pgd_entry.write(pud | DESC_TABLE);
                    pud
                } else {
                    entry & !(PAGE_SIZE - 1)
                };
                (pud as *mut u64).add(block_index).write(phys | flags);
            }
            phys += PUD_BLOCK_SIZE;
        }
    }
}
