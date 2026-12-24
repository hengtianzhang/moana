// SPDX-License-Identifier: Apache-2.0
//! Root page table capability, ASID validation, and cache for virtual address maintenance.

use core::ptr;

use moa_boot::{PAGE_SIZE, USER_STACK_TOP as USER_TOP};
use moa_uapi::{CapRights, ErrorCode, FrameOp, PhysAddr, VSpaceOp};

use super::{Tcb, TcbSlot};
use crate::arch;
use crate::config::KernelConfig;
use crate::kernel::{CacheTarget, Cap, CapabilityKind, CapabilitySlot, KernelState, RawCap, walk};
use crate::syscall::{Invocation, InvocationError, Result, invalid_cap};

/// A capability pointing to the root page table in user address space.
pub(crate) type VSpaceCap = Cap<{ CapabilityKind::VSpace }>;

impl VSpaceCap {
    /// # Safety
    ///
    /// The physical address must point to a live root page table. A non-zero ASID must be
    /// registered with this root table.
    pub(crate) const unsafe fn new_vspace(physical: PhysAddr, asid: u16) -> Self {
        // SAFETY: The caller guarantees that the root page table and ASID entry are valid.
        unsafe { Self::new(CapRights::ALL, 0, physical, asid as u64) }
    }

    pub(crate) const fn asid(&self) -> u16 {
        self.as_raw().data().truncate()
    }

    pub(crate) const fn mmu_value(&self) -> u64 {
        arch::mmu_value(self.as_raw().physical_address(), self.asid())
    }

    /// # Safety
    ///
    /// ASID must be registered with this root table.
    pub(super) const unsafe fn with_asid(&self, asid: u16) -> RawCap {
        // SAFETY: The caller guarantees that the root page table is consistent with the ASID entry.
        unsafe { self.as_raw().with_data(asid as u64) }
    }
}

const fn check_range(start: u64, end: u64) -> Result<()> {
    if start >= end {
        return Err(InvocationError::argument(ErrorCode::InvalidArgument, 0));
    }
    if end > USER_TOP {
        return Err(InvocationError::new(ErrorCode::IllegalOperation));
    }
    Ok(())
}

impl KernelState {
    /// The fast path can reuse the translation valid for the current EL0 entry. ASID registration
    /// must not be modified prior to the call.
    #[inline(always)]
    pub(crate) fn validated_mmu<C: KernelConfig, const REUSE_ACTIVE: bool>(
        &self,
        cap: &RawCap,
    ) -> Option<u64> {
        let vspace = VSpaceCap::checked_from(cap)?;
        let asid = vspace.asid();
        if asid == 0 {
            return None;
        }
        let mmu = vspace.mmu_value();
        if REUSE_ACTIVE && self.context.active_mmu == mmu {
            return Some(mmu);
        }
        (self.vm.asids.lookup_root(asid) == cap.pointer::<C, u64>()).then_some(mmu)
    }

    #[inline(always)]
    pub(super) fn validate_vspace<C: KernelConfig>(
        &self,
        cap: &VSpaceCap,
        index: u64,
    ) -> Result<*mut u64> {
        let asid = cap.asid();
        if asid == 0 {
            return Err(invalid_cap(index));
        }
        let root = self.root_for_asid(asid)?;
        if root != cap.as_raw().pointer::<C, u64>() {
            return Err(invalid_cap(index));
        }
        Ok(root)
    }

    pub(crate) unsafe fn invoke_vspace<C: KernelConfig>(
        &mut self,
        request: &Invocation,
        cap: &VSpaceCap,
    ) -> Result<()> {
        let operation = VSpaceOp::try_from(request.label)
            .ok_or(InvocationError::new(ErrorCode::IllegalOperation))?;
        request.require(2, 0)?;
        // SAFETY: Dispatch keeps the invoked capability and both message words live.
        unsafe {
            self.maintain_vspace_cache::<C, false>(
                request.thread,
                cap,
                operation,
                request.word(0),
                request.word(1),
            )
        }
    }

    /// # Safety
    ///
    /// This core keeps the capability and registered page table alive and exclusively
    /// owns both during the call.
    pub(crate) unsafe fn maintain_vspace_cache<C: KernelConfig, const SINGLE_LINE: bool>(
        &mut self,
        thread: *mut Tcb,
        cap: &VSpaceCap,
        operation: VSpaceOp,
        start: u64,
        end: u64,
    ) -> Result<()> {
        check_range(start, end)?;
        let root = self.validate_vspace::<C>(cap, 0)?;
        // SAFETY: The verified range and root table entry ensure that the maintained range lies
        // within the same valid leaf item.
        unsafe {
            let found = walk::<C>(root, start, PAGE_SIZE.ilog2());
            // Traversing down all table entries, the effective stop point is the leaf entry.
            if !found.entry.valid() {
                return if !SINGLE_LINE && (*thread).cache_progress.pending() {
                    Err(invalid_cap(0))
                } else {
                    Ok(())
                };
            }
            let size = 1u64 << found.bits;
            let base = moa_align::align_down(start, size);
            let limit = base + size;
            if end > limit {
                return Err(InvocationError::range(base, limit - 1));
            }
            let operation = match operation {
                VSpaceOp::CleanData => FrameOp::CleanData,
                VSpaceOp::InvalidateData => FrameOp::InvalidateData,
                VSpaceOp::CleanInvalidateData => FrameOp::CleanInvalidateData,
                VSpaceOp::UnifyInstruction => FrameOp::UnifyInstruction,
            };
            self.maintain_cache::<C, SINGLE_LINE>(
                thread,
                operation,
                &CacheTarget {
                    start,
                    end,
                    entry: found.entry,
                    bits: found.bits,
                    kind: CapabilityKind::VSpace,
                },
                || cap.mmu_value(),
            )
        }
    }

    pub(crate) unsafe fn finalise_vspace<C: KernelConfig>(
        &mut self,
        current: *mut Tcb,
        slot: *mut CapabilitySlot,
        cap: &VSpaceCap,
        final_cap: bool,
    ) {
        // SAFETY: The current thread is live or null. The last capability keeps the root table
        // alive during deregistration.
        unsafe {
            // Revoke a clearable internal slot of the current thread, at which point the root table
            // may still have other capability references.
            let current_slot = !current.is_null()
                && ptr::eq(slot, &raw const (*current).slots[TcbSlot::VSpace.value()]);
            let removed =
                final_cap && self.vm.asids.remove_root(cap.asid(), cap.as_raw().pointer::<C, _>());
            self.syscall.restore_registers |=
                current_slot || (removed && self.context.active_mmu == cap.mmu_value());
        }
    }
}

#[cfg(test)]
mod tests {
    use moa_uapi::ErrorCode;

    use super::check_range;

    #[test]
    fn user_range_accepts_the_exclusive_address_limit() {
        assert!(check_range(0x50000000, 0x50001000).is_ok());
        assert!(check_range(0x3ffff000, 0x40001000).is_ok());
        assert!(check_range((1 << 48) - 4096, 1 << 48).is_ok());
        assert_eq!(
            check_range((1 << 48) - 4096, (1 << 48) + 4096).unwrap_err().code(),
            ErrorCode::IllegalOperation,
        );
        assert_eq!(check_range(1 << 48, 1 << 48).unwrap_err().code(), ErrorCode::InvalidArgument);
    }
}
