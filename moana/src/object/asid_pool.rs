// SPDX-License-Identifier: Apache-2.0
//! ASID pool and its entries.

use core::{iter, ptr, slice};

use moa_uapi::{AsidControlOp, AsidPoolOp, CapRights, ErrorCode, PhysAddr};

use super::VSpaceCap;
use crate::arch;
use crate::config::KernelConfig;
use crate::kernel::{Cap, CapabilityKind, KernelState};
use crate::syscall::{Invocation, InvocationError, Result, failed_lookup, invalid_cap};

const ROOTS_PER_POOL: usize = arch::word_to_usize(AsidControlOp::POOL_SIZE) / size_of::<*mut u64>();
const WORD_BITS: usize = u64::BITS as usize;
const WORDS_PER_POOL: usize = ROOTS_PER_POOL / WORD_BITS;

const fn asid_count<C: KernelConfig>() -> usize {
    1usize << C::ASID_BITS
}

const fn asid_pool_count<C: KernelConfig>() -> usize {
    asid_count::<C>().div_ceil(ROOTS_PER_POOL)
}

const fn asid_pool_words<C: KernelConfig>() -> usize {
    let words = asid_count::<C>() / WORD_BITS;
    if words < WORDS_PER_POOL { words } else { WORDS_PER_POOL }
}

#[derive(Debug)]
#[repr(C, align(4096))]
pub(crate) struct AsidPool {
    roots: [*mut u64; ROOTS_PER_POOL],
}

pub(crate) type AsidPoolCap = Cap<{ CapabilityKind::AsidPool }>;

impl AsidPoolCap {
    const CONFIGURED_BIT: u8 = 1 << 6;

    /// # Safety
    ///
    /// Physical addresses must point to exclusive and aligned ASID pools.
    pub(crate) const unsafe fn new_unregistered(physical: PhysAddr) -> Self {
        // SAFETY: The caller guarantees that the backing object is valid and the ASID
        // pool is not yet registered.
        unsafe { Self::new_with_rights_phys(CapRights::NONE, physical) }
    }

    /// # Safety
    ///
    /// The physical address must point to a pool registered by this core, and the base must match
    /// the registered ASID range.
    pub(crate) const unsafe fn new_registered(physical: PhysAddr, base: u64) -> Self {
        // SAFETY: The caller guarantees that the pool address and ASID range
        // have already been registered.
        unsafe { Self::new(CapRights::NONE, Self::CONFIGURED_BIT, physical, base) }
    }

    #[inline(always)]
    pub(crate) const fn is_registered(&self) -> bool {
        self.meta_private() & Self::CONFIGURED_BIT != 0
    }

    const fn pool<C: KernelConfig>(&self) -> *mut AsidPool {
        self.as_raw().pointer::<C, _>()
    }

    const fn asid_base<C: KernelConfig>(&self) -> usize {
        if asid_pool_count::<C>() == 1 { 0 } else { arch::word_to_usize(self.as_raw().data()) }
    }
}

/// ASID pool pointer and two-level free bitmaps. Set indicates available for allocation.
#[derive(Debug)]
#[repr(C)]
struct AsidPoolEntry {
    pool: *mut AsidPool,
    free_slots: [u64; WORDS_PER_POOL],
    free_groups: u8,
}

impl AsidPoolEntry {
    const EMPTY: Self =
        Self { pool: ptr::null_mut(), free_slots: [0; WORDS_PER_POOL], free_groups: 0 };

    fn new(pool: *mut AsidPool, words: usize, first_pool: bool) -> Self {
        let mut free_slots = [0; WORDS_PER_POOL];
        free_slots[..words].fill(u64::MAX);
        if first_pool {
            free_slots[0] &= !1;
        }
        Self { pool, free_slots, free_groups: u8::MAX >> (u8::BITS as usize - words) }
    }

    const fn occupy(&mut self, group: usize, bit: usize) {
        self.free_slots[group] &= !(1 << bit);
        if self.free_slots[group] == 0 {
            self.free_groups &= !(1 << group);
        }
    }

    const fn release(&mut self, offset: usize) {
        let group = offset / WORD_BITS;
        self.free_slots[group] |= 1 << (offset % WORD_BITS);
        self.free_groups |= 1 << group;
    }

    /// Allocate the ASID with the smallest available number.
    unsafe fn assign(&mut self, root: *mut u64) -> Option<usize> {
        if self.free_groups == 0 {
            return None;
        }
        let group = self.free_groups.trailing_zeros() as usize;
        let bit = self.free_slots[group].trailing_zeros() as usize;
        let offset = group * WORD_BITS + bit;
        self.occupy(group, bit);
        // SAFETY: The two-level bitmap marks only the free slots in the allocable range of
        // registered pools.
        unsafe { (*self.pool).roots[offset] = root };
        Some(offset)
    }
}

const _: () = assert!(size_of::<AsidPool>() as u64 == AsidControlOp::POOL_SIZE);
const _: () = assert!(WORDS_PER_POOL == u8::BITS as usize);

/// This core's ASID pool registration table is allocated at boot time based on the
/// configured ASID bit width.
#[derive(Debug)]
#[repr(transparent)]
pub(crate) struct AsidTable(&'static mut [AsidPoolEntry]);

impl AsidTable {
    pub(crate) const fn new() -> Self {
        Self(&mut [])
    }

    #[inline(always)]
    pub(crate) const fn storage_layout<C: KernelConfig>() -> (u64, u64) {
        let bytes = asid_pool_count::<C>() * size_of::<AsidPoolEntry>();
        (bytes as u64, align_of::<AsidPoolEntry>() as u64)
    }

    /// # Safety
    ///
    /// `storage` must satisfy `storage_layout`, and be exclusively owned, zeroed, and persistently
    /// resident by this core.
    #[inline(always)]
    pub(crate) const unsafe fn from_storage<C: KernelConfig>(storage: *mut u8) -> Self {
        // SAFETY: The caller provides zeroed storage, and both the table entry pool pointer and
        // bitmap can be zero.
        Self(unsafe { slice::from_raw_parts_mut(storage.cast(), asid_pool_count::<C>()) })
    }

    /// # Safety
    ///
    /// Called during boot. The pool storage is zeroed. This core keeps the pool
    /// and root page table alive.
    #[moa_sec_macros::init]
    pub(crate) unsafe fn register_initial<C: KernelConfig>(
        &mut self,
        pool: *mut AsidPool,
        asid: u16,
        root: *mut u64,
    ) {
        let index = usize::from(asid);
        let offset = index % ROOTS_PER_POOL;
        // SAFETY: The initial pool belongs to this core. Before registration, it is
        // written to the root slot.
        unsafe { (*pool).roots[offset] = root };
        let pool_index = index / ROOTS_PER_POOL;
        let mut entry = AsidPoolEntry::new(pool, const { asid_pool_words::<C>() }, pool_index == 0);
        entry.occupy(offset / WORD_BITS, offset % WORD_BITS);
        self.0[pool_index] = entry;
    }

    fn register<C: KernelConfig>(&mut self, cap: &AsidPoolCap) -> Result<u64> {
        if cap.is_registered() {
            return Err(InvocationError::new(ErrorCode::IllegalOperation));
        }
        let pool_index = self
            .0
            .iter()
            .position(|entry| entry.pool.is_null())
            .ok_or(InvocationError::new(ErrorCode::DeleteFirst))?;
        self.0[pool_index] =
            AsidPoolEntry::new(cap.pool::<C>(), const { asid_pool_words::<C>() }, pool_index == 0);
        Ok((pool_index * ROOTS_PER_POOL) as u64)
    }

    /// Deregister the entire pool and invalidate the ASID currently in use.
    ///
    /// # Safety
    ///
    /// `cap` must be registered in this table and still keep the pool storage alive.
    unsafe fn unregister<C: KernelConfig>(&mut self, cap: &AsidPoolCap) -> bool {
        let base = cap.asid_base::<C>();
        let pool_index = base / ROOTS_PER_POOL;
        // SAFETY: The capability's base is written in when the entry is registered in this table,
        // and the corresponding table index remains valid.
        let entry = unsafe { self.0.get_unchecked_mut(pool_index) };
        if entry.pool != cap.pool::<C>() {
            return false;
        }
        let mut asids = entry.free_slots[..const { asid_pool_words::<C>() }]
            .iter()
            .enumerate()
            .flat_map(|(group, &free)| {
                let mut assigned = !free;
                if base == 0 && group == 0 {
                    assigned &= !1;
                }
                let group_base = base + group * WORD_BITS;
                iter::from_fn(move || {
                    if assigned == 0 {
                        return None;
                    }
                    let bit = assigned.trailing_zeros() as usize;
                    assigned &= assigned - 1;
                    Some((group_base + bit).truncate::<u16>())
                })
            });
        // SAFETY: The bitmap lists only ASIDs allocated by this core. Deregister them after the
        // entire invalidation batch completes.
        unsafe { arch::tlb_invalidate_asids(&mut asids) };
        *entry = AsidPoolEntry::EMPTY;
        true
    }

    /// Find the root page table registered with the ASID. Return a null pointer
    /// if no registration exists.
    #[inline]
    pub(crate) fn lookup_root(&self, asid: u16) -> *mut u64 {
        let index = usize::from(asid);
        let Some(entry) = self.0.get(index / ROOTS_PER_POOL) else { return ptr::null_mut() };
        if entry.pool.is_null() {
            return ptr::null_mut();
        }
        // SAFETY: This core keeps the pool alive during registration. Boot or
        // Retype zeroed all root slots.
        unsafe { (*entry.pool).roots[index % ROOTS_PER_POOL] }
    }

    /// Allocate an ASID from the specified pool and register the root page table.
    ///
    /// # Safety
    ///
    /// `cap` must be a capability registered by this table, `root` must be a live root page table.
    unsafe fn assign_root<C: KernelConfig>(
        &mut self,
        cap: &AsidPoolCap,
        root: *mut u64,
    ) -> Result<u16> {
        let base = cap.asid_base::<C>();
        // SAFETY: The capability's base is written in when the entry is registered in this table,
        // and the corresponding table index remains valid.
        let entry = unsafe { self.0.get_unchecked_mut(base / ROOTS_PER_POOL) };
        if entry.pool.is_null() {
            return Err(failed_lookup(0));
        }
        if entry.pool != cap.pool::<C>() {
            return Err(invalid_cap(0));
        }
        // SAFETY: Verified the pool identity. The bitmap marks only slots
        // allocable within this pool.
        let available =
            unsafe { entry.assign(root) }.ok_or(InvocationError::new(ErrorCode::DeleteFirst))?;
        Ok((base + available).truncate())
    }

    /// Remove an entry matching the given root page table, return whether the ASID was freed.
    pub(super) unsafe fn remove_root(&mut self, asid: u16, root: *mut u64) -> bool {
        let index = usize::from(asid);
        if asid == 0 {
            return false;
        }
        let Some(entry) = self.0.get_mut(index / ROOTS_PER_POOL) else { return false };
        if entry.pool.is_null() {
            return false;
        }
        let offset = index % ROOTS_PER_POOL;
        // SAFETY: The pool is registered and exclusively owned by this core. Only slots pointing to
        // the same table as the capability are cleaned.
        unsafe {
            let pool = &mut *entry.pool;
            if pool.roots[offset] == root {
                pool.roots[offset] = ptr::null_mut();
                arch::tlb_invalidate_asid(asid);
                entry.release(offset);
                return true;
            }
        }
        false
    }
}

impl KernelState {
    /// Configure the attached ASID pool and publish it in the original slot.
    pub(super) unsafe fn configure_asid_pool<C: KernelConfig>(
        &mut self,
        request: &Invocation,
    ) -> Result<()> {
        request.require(0, 1)?;
        // SAFETY: Retype the allocated, aligned pool. When not configured, the capability has no
        // copy and can be enabled in-place.
        unsafe {
            let cap: &AsidPoolCap = request.typed_cap(0)?;
            let base = self.vm.asids.register::<C>(cap)?;
            let physical = cap.as_raw().physical_address();
            (*request.extra[0]).cap = AsidPoolCap::new_registered(physical, base).into_raw();
        }
        Ok(())
    }

    pub(crate) unsafe fn invoke_asid_pool<C: KernelConfig>(
        &mut self,
        request: &Invocation,
        cap: &AsidPoolCap,
    ) -> Result<()> {
        if !cap.is_registered() || request.label != AsidPoolOp::Assign.value() {
            return Err(InvocationError::new(ErrorCode::IllegalOperation));
        }
        request.require(0, 1)?;
        // SAFETY: Slot is verified. Before allocation, checks pool identity and VSpace state.
        unsafe {
            let vspace = VSpaceCap::checked_from(request.cap(0)).ok_or(invalid_cap(1))?;
            if vspace.asid() != 0 {
                return Err(invalid_cap(1));
            }
            let asid = self.vm.asids.assign_root::<C>(cap, vspace.as_raw().pointer::<C, _>())?;
            (*request.extra[0]).cap = vspace.with_asid(asid);
        }
        Ok(())
    }

    pub(crate) unsafe fn finalise_asid_pool<C: KernelConfig>(
        &mut self,
        cap: &AsidPoolCap,
        final_cap: bool,
    ) {
        if final_cap {
            // SAFETY: The last capability still keeps the ASID pool alive. Reselect TTBR0 after
            // actual revocation.
            self.syscall.restore_registers |= unsafe { self.vm.asids.unregister::<C>(cap) };
        }
    }
}

#[cfg(test)]
mod tests {
    use core::ptr;

    use super::{AsidPool, AsidPoolEntry, ROOTS_PER_POOL, WORD_BITS};

    #[test]
    fn exhaustion_and_reuse_across_bitmap_groups() {
        let mut marker = 0u64;
        let root = &raw mut marker;
        for (words, first_pool) in [(4, true), (8, false)] {
            let mut pool = AsidPool { roots: [ptr::null_mut(); ROOTS_PER_POOL] };
            let mut entry = AsidPoolEntry::new(&raw mut pool, words, first_pool);
            if first_pool {
                pool.roots[1] = root;
                entry.occupy(0, 1);
            }
            let end = words * WORD_BITS;
            // SAFETY: All slots in the pool have been initialized, and are accessed exclusively by
            // the current test.
            unsafe {
                for offset in usize::from(first_pool) * 2..end {
                    assert_eq!(entry.assign(root), Some(offset));
                }
                assert_eq!(entry.assign(root), None);
                assert_eq!(pool.roots[0].is_null(), first_pool);
                assert!(pool.roots[end..].iter().all(|root| root.is_null()));

                for offset in [end - 1, WORD_BITS, WORD_BITS - 1] {
                    pool.roots[offset] = ptr::null_mut();
                    entry.release(offset);
                }
                for offset in [WORD_BITS - 1, WORD_BITS, end - 1] {
                    assert_eq!(entry.assign(root), Some(offset));
                    assert_eq!(pool.roots[offset], root);
                }
                assert_eq!(entry.assign(root), None);
            }
        }
    }
}
