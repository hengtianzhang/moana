// SPDX-License-Identifier: Apache-2.0
//! 通过本核私有 RAM 的 TTBR0 恒等映射建立内核 TTBR1。

use moa_align::align_down;
use moa_boot::{DESC_TABLE, PhysRange};
use moa_sizes::Sizes;
use moa_uapi::PhysAddr;

use super::descriptor::{DEVICE_BLOCK, KERNEL_BLOCK, RAM_BLOCK};
use super::layout::{DEVICE_VIRT_BASE, RAM_VIRT_BASE, phys_to_kernel};
use crate::arch;
use crate::config::KernelConfig;
use crate::memblock::{MemBlockError, Memblock, Result};

const ENTRIES: usize = usize::SZ_4K / size_of::<u64>();

struct PageTables<'a> {
    pgd: PhysAddr,
    memblock: &'a mut Memblock,
}

impl PageTables<'_> {
    /// 返回指定虚拟地址的下一级表，第一次使用该槽位时分配并链接一页。
    #[moa_sec_macros::init]
    fn child(&mut self, parent: PhysAddr, virt: u64, coverage: u64) -> Result<PhysAddr> {
        let slot = (parent.value() as *mut u64).wrapping_add(index(virt, coverage));
        // SAFETY: parent 是本次建表独占的已清零表页，此槽只用于下一级表。
        let link = unsafe { slot.read_volatile() };
        if link != 0 {
            return Ok(PhysAddr::from(link & !DESC_TABLE));
        }
        // SAFETY: memblock 只分配已恒等映射且可独占写入的私有 RAM。
        let child = unsafe { alloc_table(self.memblock)? };
        // SAFETY: 当前表尚未发布，slot 位于 parent 的 512 个表项内。
        unsafe { slot.write_volatile(child.value() | DESC_TABLE) };
        Ok(child)
    }

    /// 每次填充一张叶表内的连续表项，跨表时才重新查找父表。
    #[moa_sec_macros::init]
    fn map_blocks<const SIZE: u64>(
        &mut self,
        range: PhysRange,
        offset: u64,
        flags: u64,
    ) -> Result<()> {
        let mut phys = align_down(range.start.value(), SIZE);
        while phys < range.end.value() {
            let virt = offset + phys;
            let pud = self.child(self.pgd, virt, u64::SZ_512G)?;
            let leaf = if SIZE == u64::SZ_2M { self.child(pud, virt, u64::SZ_1G)? } else { pud };
            let first = index(virt, SIZE);
            let count = (range.end.value() - phys).div_ceil(SIZE).min((ENTRIES - first) as u64);
            for i in first..first + usize::try_from(count).unwrap() {
                let slot = (leaf.value() as *mut u64).wrapping_add(i);
                // SAFETY: 目标槽位于独占叶表内。同窗口内重合的物理块生成相同的描述符。
                unsafe { slot.write_volatile(phys | flags) };
                phys += SIZE;
            }
        }
        Ok(())
    }

    #[moa_sec_macros::init]
    fn map_window(&mut self, mut range: PhysRange, base: u64, flags: u64) -> Result<()> {
        range.end = range.end.min(PhysAddr::from(u64::SZ_64T));
        if range.is_empty() {
            return Ok(());
        }
        self.map_blocks::<{ u64::SZ_1G }>(range, base, flags)
    }
}

#[inline]
fn index(virt: u64, coverage: u64) -> usize {
    usize::try_from((virt / coverage) % ENTRIES as u64).unwrap()
}

/// # Safety
/// 分配器返回的页须已由 TTBR0 恒等映射，可独占写入且不含正在使用的对象。
#[moa_sec_macros::init]
unsafe fn alloc_table(memblock: &mut Memblock) -> Result<PhysAddr> {
    let page = memblock.alloc(u64::SZ_4K, u64::SZ_4K)?;
    for i in 0..ENTRIES {
        // SAFETY: 向外部物理页的每个对齐表项写零，物理页零也可作为 PGD。
        unsafe { (page.value() as *mut u64).wrapping_add(i).write_volatile(0) };
    }
    Ok(page)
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
    image: PhysRange,
) -> Result<()> {
    if phys_to_kernel(image.end) > DEVICE_VIRT_BASE {
        return Err(MemBlockError::InvalidRange);
    }
    // SAFETY: 启动入口保证新分配的私有页可以通过 TTBR0 独占写入。
    let pgd = unsafe { alloc_table(memblock)? };
    let mut tables = PageTables { pgd, memblock };
    let offset = phys_to_kernel(image.start) - image.start.value();
    tables.map_blocks::<{ u64::SZ_2M }>(image, offset, KERNEL_BLOCK)?;

    for i in 0..tables.memblock.memory().cnt() {
        let range = tables.memblock.memory().regions()[i];
        tables.map_window(range, RAM_VIRT_BASE, RAM_BLOCK)?;
    }
    for i in 0..tables.memblock.share().cnt() {
        let range = tables.memblock.share().regions()[i];
        tables.map_window(range, RAM_VIRT_BASE, RAM_BLOCK)?;
    }
    for range in C::IRQCHIP.mmio_ranges() {
        tables.map_window(range, DEVICE_VIRT_BASE, DEVICE_BLOCK)?;
    }

    // SAFETY: 新表保持镜像内所有在用地址的翻译，且本核仍可通过 TTBR0 执行切换代码。
    unsafe { arch::install_ttbr1(pgd, offset) };
    Ok(())
}

#[cfg(test)]
mod tests {
    extern crate std;

    use moa_boot::{DESC_TABLE, KERNEL_WINDOW_BASE, PhysRange};
    use moa_sizes::Sizes;

    use super::{
        DEVICE_BLOCK, DEVICE_VIRT_BASE, ENTRIES, KERNEL_BLOCK, PageTables, RAM_BLOCK,
        RAM_VIRT_BASE, alloc_table,
    };
    use crate::memblock::{MemBlockError, Memblock};

    #[derive(Clone)]
    #[repr(C, align(4096))]
    struct Page([u64; ENTRIES]);

    #[test]
    fn fills_sparse_windows_across_tables_from_fragmented_memory() {
        let mut pages = std::vec![Page([u64::MAX; ENTRIES]); 8];
        let base = pages.as_mut_ptr() as u64;
        let addr = |n: u64| base + n * u64::SZ_4K;
        let mut memblock = Memblock::new();
        memblock.add_memory(PhysRange::new(base, addr(8))).unwrap();
        memblock.reserve(PhysRange::new(addr(1), addr(2))).unwrap();
        // SAFETY: 分配区对应上述存活、页对齐的缓冲区，读回前由建表代码独占。
        let pgd = unsafe { alloc_table(&mut memblock).unwrap() };
        assert_eq!(pgd.value(), base);
        let mut tables = PageTables { pgd, memblock: &mut memblock };
        let image = PhysRange::new(u64::SZ_1G - 1, u64::SZ_1G + 1);
        tables.map_blocks::<{ u64::SZ_2M }>(image, KERNEL_WINDOW_BASE, KERNEL_BLOCK).unwrap();
        let ram = PhysRange::new(u64::SZ_512G - 1, u64::SZ_512G + 1);
        tables.map_window(ram, RAM_VIRT_BASE, RAM_BLOCK).unwrap();
        tables.map_window(ram, RAM_VIRT_BASE, RAM_BLOCK).unwrap();
        let device = PhysRange::new(u64::SZ_64T - 1, u64::SZ_64T + 1);
        tables.map_window(device, DEVICE_VIRT_BASE, DEVICE_BLOCK).unwrap();
        assert_eq!(
            tables.map_window(image, DEVICE_VIRT_BASE, DEVICE_BLOCK),
            Err(MemBlockError::NoMemory)
        );

        assert_eq!(pages[0].0[0], addr(2) | DESC_TABLE);
        assert_eq!(pages[1].0, [u64::MAX; ENTRIES]);
        assert_eq!(pages[2].0[..2], [addr(3) | DESC_TABLE, addr(4) | DESC_TABLE]);
        assert_eq!(pages[3].0[511], (u64::SZ_1G - u64::SZ_2M) | KERNEL_BLOCK);
        assert_eq!(pages[4].0[0], u64::SZ_1G | KERNEL_BLOCK);
        assert_eq!(pages[0].0[256..258], [addr(5) | DESC_TABLE, addr(6) | DESC_TABLE]);
        assert_eq!(pages[5].0[511], (u64::SZ_512G - u64::SZ_1G) | RAM_BLOCK);
        assert_eq!(pages[6].0[0], u64::SZ_512G | RAM_BLOCK);
        assert!(pages[5].0[..511].iter().all(|&entry| entry == 0));
        assert_eq!(pages[0].0[255], addr(7) | DESC_TABLE);
        assert_eq!(pages[7].0[511], (u64::SZ_64T - u64::SZ_1G) | DEVICE_BLOCK);
        assert_eq!(pages[0].0[128], 0);
    }
}
