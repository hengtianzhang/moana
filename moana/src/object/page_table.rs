// SPDX-License-Identifier: Apache-2.0
//! Operations on capabilities of non-root-level page tables for attachment and clearance.

use moa_boot::{PAGE_SIZE, USER_STACK_TOP as USER_TOP};
use moa_types::newtype;
use moa_uapi::{CapRights, ErrorCode, PageTableOp, PhysAddr};

use super::VSpaceCap;
use crate::arch::{self, Descriptor};
use crate::config::KernelConfig;
use crate::kernel::{
    Cap, CapabilityKind, KernelState, Mapping, RawCap, find_table_slot, install_entry, walk,
};
use crate::syscall::{Invocation, InvocationError, Result, invalid_cap};

newtype! {
    /// ASID, aligned virtual address, and parent entry coverage bits of a page table.
    pub(crate) struct PageTableMapping(u64);
}

impl PageTableMapping {
    pub(crate) const NONE: Self = Self::from(0);

    pub(crate) const fn new(asid: u16, address: u64, parent_bits: u32) -> Self {
        let address = moa_align::align_down(address, PAGE_SIZE);
        Self::from(Mapping::new(asid, address | parent_bits as u64).value())
    }

    const fn asid(self) -> u16 {
        Mapping::from(self.value()).asid()
    }

    const fn address(self) -> u64 {
        moa_align::align_down(Mapping::from(self.value()).vaddr(), PAGE_SIZE)
    }

    const fn parent_bits(self) -> u32 {
        (Mapping::from(self.value()).vaddr() & (PAGE_SIZE - 1)).truncate()
    }
}

/// A capability pointing to a page table that is not at the root level.
pub(crate) type PageTableCap = Cap<{ CapabilityKind::PageTable }>;

impl PageTableCap {
    /// # Safety
    ///
    /// The physical address must point to a live page table, and the mapping must match the actual
    /// attached location.
    /// The unmapped page table must have been zeroed.
    pub(crate) const unsafe fn new_page_table(
        physical: PhysAddr,
        mapping: PageTableMapping,
    ) -> Self {
        // SAFETY: The caller guarantees that the page table and its mapping entries are valid.
        unsafe { Self::new(CapRights::ALL, 0, physical, mapping.value()) }
    }

    pub(crate) const fn mapping(&self) -> PageTableMapping {
        PageTableMapping::from(self.as_raw().data())
    }

    /// # Safety
    ///
    /// The mapping record must be consistent with page table operations.
    const unsafe fn with_mapping(&self, mapping: PageTableMapping) -> RawCap {
        // SAFETY: The caller is responsible for maintaining consistency between the page table and
        // the mapping records.
        unsafe { self.as_raw().with_data(mapping.value()) }
    }
}

impl KernelState {
    pub(crate) unsafe fn invoke_page_table<C: KernelConfig>(
        &mut self,
        request: &Invocation,
    ) -> Result<()> {
        // SAFETY: Parameter length validation occurs before reading. Prior to submission, validate
        // ASID, page table path, and final capability state.
        unsafe {
            let cap = PageTableCap::unchecked_from(&(*request.slot).cap);
            if request.label == PageTableOp::Unmap.value() {
                let mapping = cap.mapping();
                // Page table is not mapped and has been zeroed out, and cannot derive a copy.
                if mapping == PageTableMapping::NONE {
                    return Ok(());
                }
                if !Self::final_cap(request.slot) {
                    return Err(InvocationError::new(ErrorCode::RevokeFirst));
                }
                let physical = cap.as_raw().physical_address();
                self.detach_page_table::<C>(physical, mapping);
                arch::clear_page(arch::phys_to_virt_ptr::<C, _>(physical));
                (*request.slot).cap = cap.with_mapping(PageTableMapping::NONE);
                return Ok(());
            }
            if request.label != PageTableOp::Map.value() {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
            request.require(1, 1)?;
            if cap.mapping() != PageTableMapping::NONE {
                return Err(invalid_cap(0));
            }
            let vspace = VSpaceCap::checked_from(request.cap(0)).ok_or(invalid_cap(1))?;
            let root = self.validate_vspace::<C>(vspace, 1)?;
            let address = request.word(0);
            if address >= USER_TOP {
                return Err(InvocationError::argument(ErrorCode::InvalidArgument, 0));
            }
            let found = walk::<C>(root, address, PAGE_SIZE.ilog2());
            if found.bits == PAGE_SIZE.ilog2() || found.entry.valid() {
                return Err(InvocationError::new(ErrorCode::DeleteFirst));
            }
            let physical = cap.as_raw().physical_address().value();
            install_entry(found.slot, Descriptor::table(physical));
            (*request.slot).cap =
                cap.with_mapping(PageTableMapping::new(vspace.asid(), address, found.bits));
            Ok(())
        }
    }

    /// Remove parent entry and invalidate TLB.
    ///
    /// # Safety
    ///
    /// The caller holds the last capability of the page table. mapping is the non-zero ASID mapping
    /// recorded in that capability.
    pub(crate) unsafe fn detach_page_table<C: KernelConfig>(
        &self,
        physical: PhysAddr,
        mapping: PageTableMapping,
    ) {
        let asid = mapping.asid();
        // SAFETY: The caller keeps the table storage alive. Detach only table descriptors matching
        // the physical address.
        unsafe {
            let root = self.vm.asids.lookup_root(asid);
            if !root.is_null() {
                let address = mapping.address();
                let parent_bits = mapping.parent_bits();
                let slot = find_table_slot::<C>(root, address, parent_bits, physical);
                if !slot.is_null() {
                    slot.write_volatile(0);
                    arch::tlb_invalidate_table::<C>(asid, address, parent_bits);
                }
            }
        }
    }
}
