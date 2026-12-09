// SPDX-License-Identifier: Apache-2.0
//! 通过本核私有 RAM 的 TTBR0 恒等映射建立内核 TTBR1。

use moa_boot::{
    BootInfo, ImageRegion, PAGE_SIZE, PGD_SIZE, PMD_SIZE, PT_ENTRIES, PUD_SIZE, SegmentFlags,
};
use moa_sizes::Sizes;
use moa_uapi::{CapRights, PhysAddr, PhysRange, VmAttributes};

use super::memblock::{MemBlockError, Memblock, Result};
use crate::arch;
use crate::arch::{DEVICE_VIRT_BASE, Descriptor, RAM_VIRT_BASE};
use crate::config::KernelConfig;

struct PageTables<'a> {
    pgd: PhysAddr,
    memblock: &'a mut Memblock,
}

impl PageTables<'_> {
    /// 在尚未启用的用户空间中建立一页。data 和 bss 可以共享同一尾页。
    #[moa_sec_macros::init]
    fn user_page(&mut self, va: u64, pa: PhysAddr, page: Descriptor) -> Result<()> {
        let pud = self.child(self.pgd, va, PGD_SIZE)?;
        let pmd = self.child(pud, va, PUD_SIZE)?;
        let pte = self.child(pmd, va, PMD_SIZE)?;
        let slot = (pte.value() as *mut u64).wrapping_add(index(va, PAGE_SIZE));
        let descriptor = page.with_output(pa.value());
        // SAFETY: 本核独占建表，恒等映射覆盖整张末级页表。
        unsafe {
            let old = slot.read_volatile();
            if old != 0 && old != descriptor.value() {
                return Err(MemBlockError::InvalidRange);
            }
            slot.write_volatile(descriptor.value());
        }
        Ok(())
    }

    #[moa_sec_macros::init]
    fn user_segment(&mut self, segment: &ImageRegion, page: Descriptor) -> Result<()> {
        if segment.len == 0 {
            return Ok(());
        }
        let mut va = moa_align::align_down(segment.vaddr, PAGE_SIZE);
        let mut pa = moa_align::align_down(segment.paddr.value(), PAGE_SIZE);
        let end = segment.vaddr + segment.len;
        while va < end {
            self.user_page(va, PhysAddr::from(pa), page)?;
            va += PAGE_SIZE;
            pa += PAGE_SIZE;
        }
        Ok(())
    }

    /// 返回指定虚拟地址的下一级表，第一次使用该槽位时分配并链接一页。
    #[moa_sec_macros::init]
    fn child(&mut self, parent: PhysAddr, virt: u64, coverage: u64) -> Result<PhysAddr> {
        let slot = (parent.value() as *mut u64).wrapping_add(index(virt, coverage));
        // SAFETY: parent 是本次建表独占的已清零表页，此槽只用于下一级表。
        let link = Descriptor::from(unsafe { slot.read_volatile() });
        if link.valid() {
            return Ok(PhysAddr::from(link.output()));
        }
        // SAFETY: memblock 只分配已恒等映射且可独占写入的私有 RAM。
        let child = unsafe { alloc_table(self.memblock)? };
        // SAFETY: 当前表尚未发布，slot 位于 parent 的 512 个表项内。
        unsafe { slot.write_volatile(Descriptor::table(child.value()).value()) };
        Ok(child)
    }

    /// 每次填充一张叶表内的连续表项，跨表时才重新查找父表。
    #[moa_sec_macros::init]
    fn map_blocks<const SIZE: u64>(
        &mut self,
        range: &PhysRange,
        offset: u64,
        block: Descriptor,
    ) -> Result<()> {
        let mut phys = moa_align::align_down(range.start.value(), SIZE);
        while phys < range.end.value() {
            let virt = offset + phys;
            let pud = self.child(self.pgd, virt, PGD_SIZE)?;
            let leaf = if SIZE == PMD_SIZE { self.child(pud, virt, PUD_SIZE)? } else { pud };
            let first = index(virt, SIZE);
            let count = (range.end.value() - phys).div_ceil(SIZE).min((PT_ENTRIES - first) as u64);
            for i in first..first + arch::word_to_usize(count) {
                let slot = (leaf.value() as *mut u64).wrapping_add(i);
                // SAFETY: 目标槽位于独占叶表内。同窗口内重合的物理块生成相同的描述符。
                unsafe { slot.write_volatile(block.with_output(phys).value()) };
                phys += SIZE;
            }
        }
        Ok(())
    }

    #[moa_sec_macros::init]
    fn map_window(&mut self, range: &PhysRange, base: u64, block: Descriptor) -> Result<()> {
        let window =
            PhysRange { start: range.start, end: range.end.min(PhysAddr::from(u64::SZ_64T)) };
        if window.is_empty() {
            return Ok(());
        }
        self.map_blocks::<PUD_SIZE>(&window, base, block)
    }
}

pub(crate) struct RootPages {
    pub(crate) pgd: PhysAddr,
    pub(crate) stack_page: PhysAddr,
    pub(crate) ipc_page: PhysAddr,
    pub(crate) ipc_address: u64,
}

impl RootPages {
    /// 按起始虚拟地址遍历根表以下的页表和 Frame，同地址的父表先于子表。
    ///
    /// # Safety
    /// 内核 RAM 窗口须覆盖所有页表页，遍历期间根任务页表须保持有效且不变。
    #[moa_sec_macros::init]
    pub(crate) unsafe fn visit_mappings(&self, mut visit: impl FnMut(PhysAddr, u64, u32)) {
        // SAFETY: 根表来自已完成的建表，调用者保证其页表可经 RAM 窗口读取。
        unsafe { visit_user_table(self.pgd, 0, PGD_SIZE.ilog2(), &mut visit) }
    }
}

#[moa_sec_macros::init]
unsafe fn visit_user_table(
    table: PhysAddr,
    base: u64,
    bits: u32,
    visit: &mut impl FnMut(PhysAddr, u64, u32),
) {
    // SAFETY: 表页已初始化并由启动代码独占，下一级地址来自建表时写入的描述符。
    unsafe {
        let entries = arch::phys_to_virt(table) as *const u64;
        for index in 0..PT_ENTRIES {
            let entry = Descriptor::from(entries.add(index).read_volatile());
            if !entry.valid() {
                continue;
            }
            let address = base + ((index as u64) << bits);
            let physical = PhysAddr::from(entry.output());
            let is_table = entry.is_table(bits);
            if !is_table {
                assert_eq!(bits, PAGE_SIZE.ilog2());
            }
            visit(physical, address, bits);
            if is_table {
                visit_user_table(physical, address, bits - PT_ENTRIES.ilog2(), visit);
            }
        }
    }
}

/// 建立根任务页表，分别映射用户栈与 IPC buffer 后备页。
///
/// # Safety
/// 私有 RAM 由本核恒等映射并独占，所有镜像和在用页表都已预留。
#[moa_sec_macros::init]
pub(crate) unsafe fn init_root_vspace(
    memblock: &mut Memblock,
    boot: &BootInfo,
) -> Result<RootPages> {
    let root = &boot.root_task;
    let read_write = CapRights::READ.union(CapRights::WRITE);
    let text = Descriptor::user(0, 12, CapRights::READ, VmAttributes::DEFAULT).unwrap();
    let rodata = Descriptor::user(0, 12, CapRights::READ, VmAttributes::UXN).unwrap();
    let data = Descriptor::user(0, 12, read_write, VmAttributes::UXN).unwrap();
    let mut segments =
        [(&root.text, text), (&root.rodata, rodata), (&root.data, data), (&root.bss, data)];
    // SAFETY: 本次启动分配均只使用已恒等映射的空闲物理页。
    let pgd = unsafe { alloc_table(memblock)? };
    let mut tables = PageTables { pgd, memblock };
    // 从零页之后选取第一张空闲虚拟页作为 IPC buffer。
    let mut ipc_address = PAGE_SIZE;
    segments.sort_unstable_by_key(|(segment, _)| segment.vaddr);
    for (segment, page) in segments {
        tables.user_segment(segment, page)?;
        if segment.len != 0 && moa_align::align_down(segment.vaddr, PAGE_SIZE) <= ipc_address {
            ipc_address =
                ipc_address.max(moa_align::align_up(segment.vaddr + segment.len, PAGE_SIZE));
        }
    }
    if ipc_address >= root.stack.base {
        return Err(MemBlockError::NoMemory);
    }
    // SAFETY: IPC 页由本核独占，映射给用户前清零。
    let ipc_page = unsafe { alloc_table(tables.memblock)? };
    tables.user_page(ipc_address, ipc_page, data)?;
    let stack = if root.stack.flags.contains(SegmentFlags::EXECUTE) {
        Descriptor::user(0, 12, read_write, VmAttributes::DEFAULT).unwrap()
    } else {
        data
    };
    let mut va = root.stack.base;
    let last_page = root.stack.top - PAGE_SIZE;
    while va < last_page {
        // SAFETY: 新的栈页清零后仅映射给本核根任务。
        let pa = unsafe { alloc_table(tables.memblock)? };
        tables.user_page(va, pa, stack)?;
        va += PAGE_SIZE;
    }
    // SAFETY: 最高页来自本核独占分配，启动信息发布前保持清零。
    let stack_page = unsafe { alloc_table(tables.memblock)? };
    tables.user_page(last_page, stack_page, data)?;
    Ok(RootPages { pgd, stack_page, ipc_page, ipc_address })
}

#[inline]
const fn index(virt: u64, coverage: u64) -> usize {
    arch::word_to_usize(virt / coverage) % PT_ENTRIES
}

/// # Safety
/// 分配器返回的页须已由 TTBR0 恒等映射，可独占写入且不含正在使用的对象。
#[moa_sec_macros::init]
unsafe fn alloc_table(memblock: &mut Memblock) -> Result<PhysAddr> {
    let page = memblock.alloc(PAGE_SIZE, PAGE_SIZE)?;
    for i in 0..PT_ENTRIES {
        // SAFETY: 向外部物理页的每个对齐表项写零，物理页零也可作为 PGD。
        unsafe { (page.value() as *mut u64).wrapping_add(i).write_volatile(0) };
    }
    Ok(page)
}

/// 从 memblock 建立电源恢复用的恒等映射。
///
/// # Safety
/// 启动恒等映射须覆盖分配器返回的物理页，内核镜像地址偏移须已初始化。
#[moa_sec_macros::init]
pub(super) unsafe fn init_resume_idmap(memblock: &mut Memblock) -> Result<PhysAddr> {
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

#[cfg(test)]
mod tests {
    extern crate std;

    use moa_boot::{
        DESC_TABLE, KERNEL_WINDOW_BASE, PAGE_SIZE, PGD_SIZE, PMD_SIZE, PT_ENTRIES, PUD_SIZE,
    };
    use moa_sizes::Sizes;
    use moa_uapi::PhysRange;

    use super::{
        DEVICE_VIRT_BASE, Descriptor, MemBlockError, Memblock, PageTables, RAM_VIRT_BASE,
        alloc_table,
    };

    #[derive(Clone)]
    #[repr(C, align(4096))]
    struct Page([u64; PT_ENTRIES]);

    #[test]
    fn fills_sparse_windows_across_tables_from_fragmented_memory() {
        let mut pages = std::vec![Page([u64::MAX; PT_ENTRIES]); 8];
        let base = pages.as_mut_ptr() as u64;
        let addr = |n: u64| base + n * PAGE_SIZE;
        let mut memblock = Memblock::new();
        memblock.add_memory(&PhysRange::new(base, addr(8))).unwrap();
        memblock.reserve(&PhysRange::new(addr(1), addr(2))).unwrap();
        // SAFETY: 分配区对应上述存活、页对齐的缓冲区，读回前由建表代码独占。
        let pgd = unsafe { alloc_table(&mut memblock).unwrap() };
        assert_eq!(pgd.value(), base);
        let mut tables = PageTables { pgd, memblock: &mut memblock };
        let image = PhysRange::new(PUD_SIZE - 1, PUD_SIZE + 1);
        tables
            .map_blocks::<PMD_SIZE>(&image, KERNEL_WINDOW_BASE, Descriptor::KERNEL_BLOCK)
            .unwrap();
        let ram = PhysRange::new(PGD_SIZE - 1, PGD_SIZE + 1);
        tables.map_window(&ram, RAM_VIRT_BASE, Descriptor::RAM_BLOCK).unwrap();
        tables.map_window(&ram, RAM_VIRT_BASE, Descriptor::RAM_BLOCK).unwrap();
        let device = PhysRange::new(u64::SZ_64T - 1, u64::SZ_64T + 1);
        tables.map_window(&device, DEVICE_VIRT_BASE, Descriptor::DEVICE_BLOCK).unwrap();
        assert_eq!(
            tables.map_window(&image, DEVICE_VIRT_BASE, Descriptor::DEVICE_BLOCK),
            Err(MemBlockError::NoMemory)
        );

        assert_eq!(pages[0].0[0], addr(2) | DESC_TABLE);
        assert_eq!(pages[1].0, [u64::MAX; PT_ENTRIES]);
        assert_eq!(pages[2].0[..2], [addr(3) | DESC_TABLE, addr(4) | DESC_TABLE]);
        assert_eq!(pages[3].0[511], (PUD_SIZE - PMD_SIZE) | Descriptor::KERNEL_BLOCK.value());
        assert_eq!(pages[4].0[0], PUD_SIZE | Descriptor::KERNEL_BLOCK.value());
        assert_eq!(pages[0].0[256..258], [addr(5) | DESC_TABLE, addr(6) | DESC_TABLE]);
        assert_eq!(pages[5].0[511], (PGD_SIZE - PUD_SIZE) | Descriptor::RAM_BLOCK.value());
        assert_eq!(pages[6].0[0], PGD_SIZE | Descriptor::RAM_BLOCK.value());
        assert!(pages[5].0[..511].iter().all(|&entry| entry == 0));
        assert_eq!(pages[0].0[255], addr(7) | DESC_TABLE);
        assert_eq!(pages[7].0[511], (u64::SZ_64T - PUD_SIZE) | Descriptor::DEVICE_BLOCK.value());
        assert_eq!(pages[0].0[128], 0);
    }
}
