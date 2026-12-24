// SPDX-License-Identifier: Apache-2.0
//! Allocate the boot page table, link parent-child tables, and populate leaf entries.

use core::marker::PhantomData;

use moa_boot::{ImageRegion, PAGE_SIZE, PGD_SIZE, PMD_SIZE, PT_ENTRIES, PUD_SIZE};
use moa_uapi::{PhysAddr, PhysRange};

use crate::arch::{self, Descriptor};
use crate::config::KernelConfig;
use crate::init::memblock::{MemBlockError, Memblock, Result};

pub(super) trait TableMapping {
    fn table_ptr(page: PhysAddr) -> *mut u64;
}

pub(super) struct IdentityMapping;

impl TableMapping for IdentityMapping {
    #[inline(always)]
    fn table_ptr(page: PhysAddr) -> *mut u64 {
        page.value() as *mut u64
    }
}

impl<C: KernelConfig> TableMapping for C {
    #[inline(always)]
    fn table_ptr(page: PhysAddr) -> *mut u64 {
        arch::phys_to_virt_ptr::<C, _>(page)
    }
}

pub(super) struct PageTables<'a, M> {
    pub(super) pgd: PhysAddr,
    pub(super) memblock: &'a mut Memblock,
    mapping: PhantomData<M>,
}

impl<'a, M: TableMapping> PageTables<'a, M> {
    #[inline(always)]
    pub(super) const fn new(pgd: PhysAddr, memblock: &'a mut Memblock) -> Self {
        Self { pgd, memblock, mapping: PhantomData }
    }

    /// Allocate a page in user space, which is not yet enabled. The data and bss sections can share
    /// the same tail page.
    #[moa_sec_macros::init]
    pub(super) fn user_page(&mut self, va: u64, pa: PhysAddr, page: Descriptor) -> Result<()> {
        let pud = self.child(self.pgd, va, PGD_SIZE)?;
        let pmd = self.child(pud, va, PUD_SIZE)?;
        let pte = self.child(pmd, va, PMD_SIZE)?;
        let slot = M::table_ptr(pte).wrapping_add(index(va, PAGE_SIZE));
        let descriptor = page.with_output(pa.value());
        // SAFETY: This core exclusively builds the table, using mappings that cover the entire
        // last-level page table.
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
    pub(super) fn user_segment(&mut self, segment: &ImageRegion, page: Descriptor) -> Result<()> {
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

    /// Return the next-level table for a specified virtual address, allocating and linking a page
    /// upon first use of the slot.
    #[moa_sec_macros::init]
    fn child(&mut self, parent: PhysAddr, virt: u64, coverage: u64) -> Result<PhysAddr> {
        let slot = M::table_ptr(parent).wrapping_add(index(virt, coverage));
        // SAFETY: Parent is the exclusively allocated, zeroed table page for this table creation.
        // This slot is intended solely for use by the next-level table.
        let link = Descriptor::from(unsafe { slot.read_volatile() });
        if link.valid() {
            return Ok(PhysAddr::from(link.output()));
        }
        // SAFETY: Memblock allocates only private RAM that is already mapped and
        // can be exclusively written.
        let child = unsafe { alloc_table::<M>(self.memblock)? };
        // SAFETY: The current table has not been published. The slot is located within the 512
        // table entries of the parent.
        unsafe { slot.write_volatile(Descriptor::table(child.value()).value()) };
        Ok(child)
    }

    /// Fill consecutive entries within a leaf table entry at a time. Only relookup the parent table
    /// when crossing table boundaries.
    #[moa_sec_macros::init]
    pub(super) fn map_blocks<const SIZE: u64>(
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
                let slot = M::table_ptr(leaf).wrapping_add(i);
                // SAFETY: Target slot is within the exclusive leaf table. Physical pages
                // overlapping in the same window generate identical descriptors.
                unsafe { slot.write_volatile(block.with_output(phys).value()) };
                phys += SIZE;
            }
        }
        Ok(())
    }

    #[moa_sec_macros::init]
    pub(super) fn map_window(
        &mut self,
        range: &PhysRange,
        offset: u64,
        physical_end: PhysAddr,
        block: Descriptor,
    ) -> Result<()> {
        let window = PhysRange { start: range.start, end: range.end.min(physical_end) };
        if window.is_empty() {
            return Ok(());
        }
        self.map_blocks::<PUD_SIZE>(&window, offset, block)
    }
}

#[inline]
const fn index(virt: u64, coverage: u64) -> usize {
    arch::word_to_usize(virt / coverage) % PT_ENTRIES
}

/// # Safety
///
/// The allocator returns pages that must be mapped according to the M specification and are
/// writable exclusively.
#[moa_sec_macros::init]
pub(super) unsafe fn alloc_table<M: TableMapping>(memblock: &mut Memblock) -> Result<PhysAddr> {
    let page = memblock.alloc(PAGE_SIZE, PAGE_SIZE)?;
    let entries = M::table_ptr(page);
    for i in 0..PT_ENTRIES {
        // SAFETY: Write zeros to each aligned table entry for external physical pages, and physical
        // page zero can also serve as PGD.
        unsafe { entries.wrapping_add(i).write_volatile(0) };
    }
    Ok(page)
}

#[cfg(test)]
mod tests {
    extern crate std;

    use moa_boot::{
        DESC_TABLE, KERNEL_WINDOW_BASE, PAGE_SIZE, PGD_SIZE, PMD_SIZE, PT_ENTRIES, PUD_SIZE,
    };
    use moa_sizes::Sizes;
    use moa_uapi::{PhysAddr, PhysRange};

    use super::{Descriptor, IdentityMapping, MemBlockError, Memblock, PageTables, alloc_table};
    use crate::arch::{DEVICE_VIRT_BASE, DEVICE_WINDOW_SIZE, RAM_VIRT_BASE, RAM_WINDOW_SIZE};

    #[derive(Clone)]
    #[repr(C, align(4096))]
    struct Page([u64; PT_ENTRIES]);

    #[test]
    fn fills_sparse_windows_across_tables_from_fragmented_memory() {
        let mut pages = std::vec![Page([u64::MAX; PT_ENTRIES]); 9];
        let base = pages.as_mut_ptr() as u64;
        let addr = |n: u64| base + n * PAGE_SIZE;
        let mut memblock = Memblock::new();
        memblock.add_memory(&PhysRange::new(base, addr(9))).unwrap();
        memblock.reserve(&PhysRange::new(addr(1), addr(2))).unwrap();
        // SAFETY: The builder has exclusive access to the live, page-aligned buffer until readback.
        let pgd = unsafe { alloc_table::<IdentityMapping>(&mut memblock).unwrap() };
        assert_eq!(pgd.value(), base);
        let mut tables = PageTables::<IdentityMapping>::new(pgd, &mut memblock);
        let image = PhysRange::new(PUD_SIZE - 1, PUD_SIZE + 1);
        tables
            .map_blocks::<PMD_SIZE>(&image, KERNEL_WINDOW_BASE, Descriptor::KERNEL_BLOCK)
            .unwrap();
        let ram = PhysRange::new(PGD_SIZE - 1, PGD_SIZE + 1);
        let ram_end = PhysAddr::from(RAM_WINDOW_SIZE);
        tables.map_window(&ram, RAM_VIRT_BASE, ram_end, Descriptor::RAM_BLOCK).unwrap();
        tables.map_window(&ram, RAM_VIRT_BASE, ram_end, Descriptor::RAM_BLOCK).unwrap();
        let device_end = PhysAddr::from(DEVICE_WINDOW_SIZE);
        let device = PhysRange::new(DEVICE_WINDOW_SIZE - 1, DEVICE_WINDOW_SIZE + 1);
        tables.map_window(&device, DEVICE_VIRT_BASE, device_end, Descriptor::DEVICE_BLOCK).unwrap();
        let shifted_base = u64::SZ_128T;
        let ram_end = shifted_base + RAM_WINDOW_SIZE;
        let high_ram = PhysRange::new(ram_end - 1, ram_end + 1);
        tables
            .map_window(
                &high_ram,
                RAM_VIRT_BASE - shifted_base,
                PhysAddr::from(ram_end),
                Descriptor::RAM_BLOCK,
            )
            .unwrap();
        assert_eq!(
            tables.map_window(&image, DEVICE_VIRT_BASE, device_end, Descriptor::DEVICE_BLOCK),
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
        assert_eq!(
            pages[7].0[511],
            (DEVICE_WINDOW_SIZE - PUD_SIZE) | Descriptor::DEVICE_BLOCK.value()
        );
        assert_eq!(pages[0].0[511], addr(8) | DESC_TABLE);
        let last_block = moa_align::align_down(ram_end - 1, PUD_SIZE);
        assert_eq!(pages[8].0[511], last_block | Descriptor::RAM_BLOCK.value());
        assert_eq!(pages[0].0[128], 0);
    }
}
