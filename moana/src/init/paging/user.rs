// SPDX-License-Identifier: Apache-2.0
//! Set up the page table for the root task and enumerate initial mappings.

use moa_boot::{BootInfo, PAGE_SIZE, PGD_SIZE, PT_ENTRIES, SegmentFlags};
use moa_uapi::{CapRights, PhysAddr, VmAttributes};

use super::builder::{PageTables, alloc_table};
use crate::arch::{self, Descriptor};
use crate::config::KernelConfig;
use crate::init::memblock::{MemBlockError, Memblock, Result};

pub(crate) struct RootPages {
    pub(crate) pgd: PhysAddr,
    pub(crate) stack_page: PhysAddr,
    pub(crate) ipc_page: PhysAddr,
    pub(crate) ipc_address: u64,
}

impl RootPages {
    /// Traverse page tables and frames below the page table root starting from the virtual address,
    /// with parent tables preceding child tables at the same address.
    ///
    /// # Safety
    ///
    /// The kernel RAM window must cover all page table pages, and during traversal, the root task
    /// page table must remain valid and unchanged.
    #[moa_sec_macros::init]
    pub(crate) unsafe fn visit_mappings<C: KernelConfig>(
        &self,
        mut visit: impl FnMut(PhysAddr, u64, u32),
    ) {
        // SAFETY: The root table comes from a completed table setup. The caller guarantees that the
        // page table can be read through the RAM window.
        unsafe { visit_user_table::<C>(self.pgd, 0, PGD_SIZE.ilog2(), &mut visit) }
    }
}

#[moa_sec_macros::init]
unsafe fn visit_user_table<C: KernelConfig>(
    table: PhysAddr,
    base: u64,
    bits: u32,
    visit: &mut impl FnMut(PhysAddr, u64, u32),
) {
    // SAFETY: The page table has been initialized and is exclusively held by the boot code. The
    // next-level address comes from the descriptor written during table creation.
    unsafe {
        let entries = arch::phys_to_virt::<C>(table) as *const u64;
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
                visit_user_table::<C>(physical, address, bits - PT_ENTRIES.ilog2(), visit);
            }
        }
    }
}

/// Set up the root task's page table. Map the user stack and the page backing
/// the IPC buffer separately.
///
/// # Safety
///
/// The kernel RAM window covers this core's private RAM. All image and in-use
/// page tables are reserved.
#[moa_sec_macros::init]
pub(crate) unsafe fn init_root_vspace<C: KernelConfig>(
    memblock: &mut Memblock,
    boot: &BootInfo,
) -> Result<RootPages> {
    const READ_WRITE: CapRights = CapRights::READ.union(CapRights::WRITE);
    const TEXT: Descriptor =
        Descriptor::user(0, PAGE_SIZE.ilog2(), CapRights::READ, VmAttributes::DEFAULT).unwrap();
    const RODATA: Descriptor =
        Descriptor::user(0, PAGE_SIZE.ilog2(), CapRights::READ, VmAttributes::UXN).unwrap();
    const DATA: Descriptor =
        Descriptor::user(0, PAGE_SIZE.ilog2(), READ_WRITE, VmAttributes::UXN).unwrap();
    const EXECUTABLE_STACK: Descriptor =
        Descriptor::user(0, PAGE_SIZE.ilog2(), READ_WRITE, VmAttributes::DEFAULT).unwrap();

    let root = &boot.root_task;
    let mut segments =
        [(&root.text, TEXT), (&root.rodata, RODATA), (&root.data, DATA), (&root.bss, DATA)];
    // SAFETY: All allocations during this boot use only physically idle pages already
    // mapped into the RAM window.
    let pgd = unsafe { alloc_table::<C>(memblock)? };
    let mut tables = PageTables::<C>::new(pgd, memblock);
    // Select the first available virtual page after the zero page as an IPC buffer.
    let mut ipc_address = PAGE_SIZE;
    // Page table has four fixed entries. Sort directly to allow code to be collected along with the
    // root task's table creation.
    for index in 1..segments.len() {
        let mut slot = index;
        while slot > 0 && segments[slot - 1].0.vaddr > segments[slot].0.vaddr {
            segments.swap(slot - 1, slot);
            slot -= 1;
        }
    }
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
    // SAFETY: IPC pages are exclusively owned by this core and are zeroed before
    // being mapped to userspace.
    let ipc_page = unsafe { alloc_table::<C>(tables.memblock)? };
    tables.user_page(ipc_address, ipc_page, DATA)?;
    let stack =
        if root.stack.flags.contains(SegmentFlags::EXECUTE) { EXECUTABLE_STACK } else { DATA };
    let mut va = root.stack.base;
    let last_page = root.stack.top - PAGE_SIZE;
    while va < last_page {
        // SAFETY: After zeroing the new stack page, it is mapped only to this core's root task.
        let pa = unsafe { alloc_table::<C>(tables.memblock)? };
        tables.user_page(va, pa, stack)?;
        va += PAGE_SIZE;
    }
    // SAFETY: The highest page is exclusively allocated by this core and remains zeroed before
    // startup information is published.
    let stack_page = unsafe { alloc_table::<C>(tables.memblock)? };
    tables.user_page(last_page, stack_page, DATA)?;
    Ok(RootPages { pgd, stack_page, ipc_page, ipc_address })
}
