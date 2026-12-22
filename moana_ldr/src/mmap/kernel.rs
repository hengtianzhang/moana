//! 每核启动用的低地址私有 RAM 恒等映射与高地址内核入口映射。

use core::mem::MaybeUninit;
use core::{ptr, slice};

use moa_align::{align_down, is_aligned};
use moa_boot::{
    DESC_CONT, DESC_TABLE, KERNEL_WINDOW_BASE, PAGE_SIZE, PGD_SIZE, PMD_CONT_SIZE, PMD_SIZE,
    PT_ENTRIES, PUD_SIZE,
};
use moa_uapi::{PhysAddr, PhysRange};

use super::descriptor::BOOT_MM_NORMALFLAGS;
use super::pud::map_pud_blocks;

// 入口窗口从 TTBR1 的最低虚拟地址开始，各级均从第零项连续填表。
const _: () = assert!(KERNEL_WINDOW_BASE.wrapping_neg() == PGD_SIZE * PT_ENTRIES as u64);

/// 为一个 CPU 建立私有 RAM 的 `TTBR0`，使用 1 GiB 的 PUD 块。
///
/// # Safety
/// `tables` 须按页对齐、可写、恒等映射且独占，页表尚未启用。
/// 须预留一页 PGD 和每个命中槽的一页 PUD。RAM 须位于 48 位低地址空间内。
pub(crate) unsafe fn write_kernel_ttbr0(tables: PhysAddr, rams: &[PhysRange], extra: &[PhysRange]) {
    let pgd = tables.value();
    let mut next = pgd + PAGE_SIZE;
    // SAFETY: 调用者预留了足够的独占页，清零 PGD 和每张新分配的 PUD。
    unsafe {
        let clear = |page: u64| ptr::write_bytes(page as *mut u64, 0, PT_ENTRIES);
        clear(pgd);
        map_pud_blocks(pgd, rams, 0, BOOT_MM_NORMALFLAGS, &mut next, clear);
        map_pud_blocks(pgd, extra, 0, BOOT_MM_NORMALFLAGS, &mut next, clear);
    }
}

/// 连续入口映射所需的各级子表页数。
pub(crate) struct Ttbr1Tables {
    pud: usize,
    pmd: usize,
}

impl Ttbr1Tables {
    pub(crate) fn new(mapped: &PhysRange) -> Self {
        let len = mapped.end.value() - mapped.start.value();
        let pmd = usize::try_from(len.div_ceil(PUD_SIZE)).expect("TTBR1 PMD count");
        Self { pud: pmd.div_ceil(PT_ENTRIES), pmd }
    }

    pub(crate) const fn pages(&self) -> usize {
        1 + self.pud + self.pmd
    }
}

/// 为一个 CPU 建立入口 `TTBR1` 页表。
/// 从 [`KERNEL_WINDOW_BASE`] 连续映射 `mapped`，所有块均允许 `EL1` 读、写和执行。
/// 物理起点按 32 MiB 对齐时，为每组完整的 16 个块设置 `CONT`。
/// # Safety
/// `tables` 须按页对齐，能容纳 [`Ttbr1Tables::pages`] 给出的全部页表，
/// 这些页须连续、独占、可写、恒等映射且未启用。
/// `mapped` 须非空、按 2 MiB 对齐，并能完整映射到 48 位高地址空间。
pub(crate) unsafe fn write_kernel_ttbr1(tables: PhysAddr, mapped: &PhysRange) {
    let counts = Ttbr1Tables::new(mapped);
    let entries = counts.pages() * PT_ENTRIES;
    // SAFETY: 调用者已按相同的页数预留整段独占存储，各项在下面逐一初始化。
    let tables =
        unsafe { slice::from_raw_parts_mut(tables.value() as *mut MaybeUninit<u64>, entries) };
    let (pgd, rest) = tables.split_at_mut(PT_ENTRIES);
    let (pud, pmd) = rest.split_at_mut(counts.pud * PT_ENTRIES);
    for (parents, children, count) in
        [(pgd, pud.as_ptr(), counts.pud), (pud, pmd.as_ptr(), counts.pmd)]
    {
        write_descriptors(parents, count, |i| {
            (children.addr() as u64 + i as u64 * PAGE_SIZE) | DESC_TABLE
        });
    }

    let start = mapped.start.value();
    let end = mapped.end.value();
    let contiguous_end =
        if is_aligned(start, PMD_CONT_SIZE) { align_down(end, PMD_CONT_SIZE) } else { start };
    let blocks = (end - start) / PMD_SIZE;
    write_descriptors(pmd, blocks as usize, |index| {
        let paddr = start + index as u64 * PMD_SIZE;
        let contiguous = if paddr < contiguous_end { DESC_CONT } else { 0 };
        paddr | BOOT_MM_NORMALFLAGS | contiguous
    });
}

fn write_descriptors(
    entries: &mut [MaybeUninit<u64>],
    count: usize,
    descriptor: impl Fn(usize) -> u64,
) {
    let (used, unused) = entries.split_at_mut(count);
    for (index, entry) in used.iter_mut().enumerate() {
        entry.write(descriptor(index));
    }
    unused.fill(MaybeUninit::new(0));
}

#[cfg(test)]
mod tests {
    extern crate std;

    use moa_boot::{
        DESC_CONT, DESC_TABLE, PAGE_SIZE, PGD_SIZE, PMD_CONT_SIZE, PMD_SIZE, PT_ENTRIES, PUD_SIZE,
    };
    use moa_uapi::{PhysAddr, PhysRange};

    use super::{BOOT_MM_NORMALFLAGS, write_kernel_ttbr0, write_kernel_ttbr1};
    use crate::mmap::count_pud_tables;

    #[derive(Clone)]
    #[repr(C, align(4096))]
    struct Page([u64; PT_ENTRIES]);

    #[test]
    fn ttbr1_maps_across_pgd_and_pud_boundaries() {
        let start = PMD_CONT_SIZE;
        let mapped = PhysRange::new(start, start + PGD_SIZE + PMD_SIZE);
        let pmd_pages = PT_ENTRIES + 1;
        let table_pages = 1 + 2 + pmd_pages;
        let mut tables = std::vec![Page([u64::MAX; PT_ENTRIES]); table_pages + 1];
        let base = tables.as_mut_ptr() as u64;
        // SAFETY: 全部表页对齐、连续且独占，末尾多留一页检查写入边界。
        unsafe { write_kernel_ttbr1(PhysAddr::from(base), &mapped) };

        let link = |page: usize| (base + page as u64 * PAGE_SIZE) | DESC_TABLE;
        assert_eq!(tables[0].0[..2], [link(1), link(2)]);
        assert!(tables[0].0[2..].iter().all(|&e| e == 0));
        let pmd_start = 3;
        for (index, &entry) in tables[1].0.iter().enumerate() {
            assert_eq!(entry, link(pmd_start + index));
        }
        assert_eq!(tables[2].0[0], link(pmd_start + PT_ENTRIES));
        assert!(tables[2].0[1..].iter().all(|&e| e == 0));
        for (index, &entry) in
            tables[pmd_start..table_pages - 1].iter().flat_map(|p| &p.0).enumerate()
        {
            let pa = start + index as u64 * PMD_SIZE;
            assert_eq!(entry, pa | BOOT_MM_NORMALFLAGS | DESC_CONT);
        }
        let last = &tables[table_pages - 1].0;
        assert_eq!(last[0], (start + PGD_SIZE) | BOOT_MM_NORMALFLAGS);
        assert!(last[1..].iter().all(|&e| e == 0));
        assert_eq!(tables[table_pages].0, [u64::MAX; PT_ENTRIES]);
    }

    #[test]
    fn private_ttbr0_maps_only_touched_gib_blocks() {
        let high = 3 * PGD_SIZE + 2 * PUD_SIZE;
        let rams = [
            PhysRange::new(high + PAGE_SIZE, high + 2 * PAGE_SIZE),
            PhysRange::new(PGD_SIZE - PAGE_SIZE, PGD_SIZE + PAGE_SIZE),
            PhysRange::new(5 * PUD_SIZE + 1, 6 * PUD_SIZE),
            PhysRange::new(high + 3 * PAGE_SIZE, high + 4 * PAGE_SIZE),
        ];
        assert_eq!(count_pud_tables(&rams, 0, &mut [false; PT_ENTRIES]), 3);

        let mut tables = std::vec![Page([u64::MAX; PT_ENTRIES]); 5];
        let pgd = tables.as_mut_ptr() as u64;
        // SAFETY: 前四页对齐、连续且独占，第五页用于检查写入边界。
        unsafe { write_kernel_ttbr0(PhysAddr::from(pgd), &rams, &[]) };

        for (slot, &entry) in tables[0].0.iter().enumerate() {
            let blocks: &[usize] = match slot {
                0 => &[5, PT_ENTRIES - 1],
                1 => &[0],
                3 => &[2],
                _ => {
                    assert_eq!(entry, 0);
                    continue;
                },
            };
            assert_eq!(entry & (PAGE_SIZE - 1), DESC_TABLE);
            let page = ((entry - DESC_TABLE - pgd) / PAGE_SIZE) as usize;
            assert!((1..=3).contains(&page));
            for (block, &descriptor) in tables[page].0.iter().enumerate() {
                let pa = slot as u64 * PGD_SIZE + block as u64 * PUD_SIZE;
                let expected = if blocks.contains(&block) { pa | BOOT_MM_NORMALFLAGS } else { 0 };
                assert_eq!(descriptor, expected);
            }
        }
        assert_eq!(tables[4].0, [u64::MAX; PT_ENTRIES]);
    }
}
