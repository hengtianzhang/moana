// SPDX-License-Identifier: Apache-2.0
//! Page table traversal, descriptor updates, and capability mapping entry updates.

use core::ptr;

use moa_boot::{PAGE_SIZE, PGD_SIZE, PMD_SIZE, PT_ENTRIES, PUD_SIZE};
use moa_types::newtype;
use moa_uapi::PhysAddr;

use crate::arch::{self, Descriptor};
use crate::config::KernelConfig;

const LEVELS: [u32; 4] = [PGD_SIZE.ilog2(), PUD_SIZE.ilog2(), PMD_SIZE.ilog2(), PAGE_SIZE.ilog2()];

newtype! {
    /// Mapping records for Frame and `PageTable` capabilities. An ASID of
    /// zero indicates no mapping.
    pub(crate) struct Mapping(u64);
}

impl Mapping {
    pub(crate) const NONE: Self = Self::from(0);

    pub(crate) const fn new(asid: u16, address: u64) -> Self {
        Self::from((address << 16) | asid as u64)
    }

    pub(crate) const fn asid(self) -> u16 {
        (self.value() & 0xffff) as u16
    }

    pub(crate) const fn vaddr(self) -> u64 {
        self.value() >> 16
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Walk {
    pub(crate) slot: *mut u64,
    pub(crate) bits: u32,
    pub(crate) entry: Descriptor,
}

impl Walk {
    #[inline(always)]
    unsafe fn read(table: *mut u64, address: u64, bits: u32) -> Self {
        let index = arch::word_to_usize(address >> bits) & (PT_ENTRIES - 1);
        // SAFETY: Table points to a live page table. Index is within the table.
        unsafe {
            let slot = table.add(index);
            let entry = Descriptor::from(slot.read_volatile());
            Self { slot, bits, entry }
        }
    }
}

#[inline(always)]
pub(crate) unsafe fn walk<C: KernelConfig>(root: *mut u64, address: u64, stop: u32) -> Walk {
    let mut table = root;
    for bits in LEVELS {
        // SAFETY: The root table is guaranteed valid by ASID entry, and table descriptors are
        // established solely by the kernel and point to complete page tables.
        let found = unsafe { Walk::read(table, address, bits) };
        if bits <= stop || !found.entry.is_table(bits) {
            return found;
        }
        table = arch::phys_to_virt_ptr::<C, _>(PhysAddr::from(found.entry.output()));
    }
    unreachable!()
}

/// Find a slot at the specified level. Return None if the ancestor is missing or
/// occupied by a leaf mapping.
#[inline(always)]
pub(crate) unsafe fn walk_to_level<C: KernelConfig>(
    root: *mut u64,
    address: u64,
    stop: u32,
) -> Option<Walk> {
    let mut table = root;
    for bits in LEVELS {
        // SAFETY: The caller guarantees the validity of the root table, and subsequent descents
        // proceed only through valid table descriptors.
        let found = unsafe { Walk::read(table, address, bits) };
        if bits == stop {
            return Some(found);
        }
        if !found.entry.is_table(bits) {
            return None;
        }
        table = arch::phys_to_virt_ptr::<C, _>(PhysAddr::from(found.entry.output()));
    }
    None
}

/// Find the parent entry at the record level, returning the slot only if it still
/// points to the same page table.
#[inline(always)]
pub(crate) unsafe fn find_table_slot<C: KernelConfig>(
    root: *mut u64,
    address: u64,
    parent_bits: u32,
    physical: PhysAddr,
) -> *mut u64 {
    let [pgd, pud, ..] = LEVELS;
    let mut table = root;
    // SAFETY: The caller keeps the root table alive. The recorded parent
    // entry is in a PGD, PUD or PMD.
    unsafe {
        for bits in [pgd, pud] {
            if bits == parent_bits {
                break;
            }
            let found = Walk::read(table, address, bits);
            if !found.entry.is_table(bits) {
                return ptr::null_mut();
            }
            table = arch::phys_to_virt_ptr::<C, _>(PhysAddr::from(found.entry.output()));
        }
        let found = Walk::read(table, address, parent_bits);
        if found.entry == Descriptor::table(physical.value()) {
            found.slot
        } else {
            ptr::null_mut()
        }
    }
}

/// Teardown a validated leaf descriptor, then invalidate the translation for the virtual address
/// associated with this core.
#[inline(always)]
pub(crate) unsafe fn clear_leaf(slot: *mut u64, asid: u16, address: u64) {
    // SAFETY: Caller has verified leaf entries. This core performs exclusive write, address aligned
    // to leaf entry granularity.
    unsafe {
        ptr::write_volatile(slot, 0);
        arch::tlb_invalidate_leaf(asid, address);
    }
}

pub(crate) unsafe fn install_entry(slot: *mut u64, descriptor: Descriptor) {
    // SAFETY: This field is empty. The old translation has been invalidated. The new translation is
    // used after returning to EL0 in a synchronous manner.
    unsafe {
        ptr::write_volatile(slot, descriptor.value());
    }
    arch::pte_sync();
}
