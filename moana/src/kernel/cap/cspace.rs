// SPDX-License-Identifier: Apache-2.0
//! Capability slot layout and `CSpace` lookup.

use core::marker::PhantomData;
use core::mem::{align_of, offset_of, size_of};
use core::{ptr, result};

use moa_sizes::Sizes;
use moa_uapi::{CAP_ADDRESS_BITS, LookupError};

use super::RawCap;
use crate::arch;
use crate::config::KernelConfig;
use crate::object::CNodeCap;
use crate::syscall::{InvocationError, Result};

/// Capability derivation chain node. The low two bits of the successor
/// pointer store derivation flags.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(crate) struct MdbNode {
    previous: *mut CapabilitySlot,
    next_flags: usize,
}

impl MdbNode {
    const FIRST_BADGED: usize = 1 << 0;
    const REVOCABLE: usize = 1 << 1;
    const FLAGS_MASK: usize = Self::FIRST_BADGED | Self::REVOCABLE;

    const fn initial_flags(revocable: bool) -> usize {
        if revocable { Self::FLAGS_MASK } else { 0 }
    }

    const fn unlinked(revocable: bool) -> Self {
        Self { previous: ptr::null_mut(), next_flags: Self::initial_flags(revocable) }
    }

    #[inline(always)]
    pub(crate) fn new(
        previous: *mut CapabilitySlot,
        next: *mut CapabilitySlot,
        revocable: bool,
    ) -> Self {
        Self { previous, next_flags: next as usize | Self::initial_flags(revocable) }
    }

    #[inline(always)]
    pub(crate) const fn prev(&self) -> *mut CapabilitySlot {
        self.previous
    }

    #[inline(always)]
    pub(crate) const fn set_prev(&mut self, previous: *mut CapabilitySlot) {
        self.previous = previous;
    }

    #[inline(always)]
    pub(crate) const fn next(&self) -> *mut CapabilitySlot {
        (self.next_flags & !Self::FLAGS_MASK) as *mut CapabilitySlot
    }

    #[inline(always)]
    pub(crate) fn set_next(&mut self, next: *mut CapabilitySlot) {
        self.replace_next(next);
    }

    #[inline(always)]
    pub(crate) fn replace_next(&mut self, next: *mut CapabilitySlot) -> *mut CapabilitySlot {
        let old = self.next_flags;
        self.next_flags = next as usize | (old & Self::FLAGS_MASK);
        (old & !Self::FLAGS_MASK) as *mut CapabilitySlot
    }

    #[inline(always)]
    pub(crate) const fn is_first_badged(&self) -> bool {
        self.next_flags & Self::FIRST_BADGED != 0
    }

    #[inline(always)]
    pub(crate) const fn is_revocable(&self) -> bool {
        self.next_flags & Self::REVOCABLE != 0
    }

    #[inline(always)]
    pub(crate) const fn inherit_first_badged(&mut self, removed: &Self) {
        self.next_flags |= removed.next_flags & Self::FIRST_BADGED;
    }
}

/// Capability slot, each capability and its derived relationship occupies two machine words.
///
/// Slot addresses remain unchanged when moving a capability. Slot memory is held by the owning
/// kernel object.
/// The empty slot is represented solely by a zeroed capability header, at which point both the
/// capability data and derived links are invalid.
#[repr(C)]
#[derive(Debug)]
pub(crate) struct CapabilitySlot {
    pub(crate) cap: RawCap,
    pub(crate) mdb: MdbNode,
}

impl CapabilitySlot {
    /// Construct a slot without inheritance relationship. A non-empty capability is used for
    /// initial capability assignment.
    #[inline(always)]
    pub(crate) const fn new(cap: RawCap) -> Self {
        Self { cap, mdb: MdbNode::unlinked(!cap.is_empty()) }
    }
}

/// Reuse root node decoding for multiple lookups within the same `CSpace`.
pub(crate) struct CSpaceLookup<'a, C> {
    root: &'a RawCap,
    base: *mut CapabilitySlot,
    guard: u64,
    radix: u64,
    single_level: bool,
    config: PhantomData<C>,
}

impl<'a, C: KernelConfig> CSpaceLookup<'a, C> {
    #[inline(always)]
    pub(crate) const fn new(root: &'a RawCap) -> Self {
        let radix = CNodeCap::decode_radix(root);
        let data = CNodeCap::decode_guard(root);
        let single_level = CNodeCap::covers_full_address(root);
        let guard = data.guard();
        let base = root.pointer::<C, _>();
        Self { root, base, guard, radix, single_level, config: PhantomData }
    }

    #[inline(always)]
    fn root_slot(&self, index: u64, guard_mismatch: u64) -> *mut CapabilitySlot {
        let mismatch = guard_mismatch | u64::from(!self.single_level);
        // Constrain the final address of candidate slots first. Without index validation, the
        // candidate address might cross slot table boundaries.
        let slot = self.base.wrapping_add(arch::word_to_usize(index));
        arch::mask_pointer_for_speculation(slot, mismatch)
    }

    /// Fast path lookup. Returns a null pointer on failure.
    ///
    /// # Safety
    ///
    /// Keep the root and all reachable slot tables alive with a valid layout throughout the lookup.
    #[inline(always)]
    pub(crate) unsafe fn find_slot(&self, path: u64) -> *mut CapabilitySlot {
        let index = path ^ (self.guard << self.radix);
        let guard_mismatch = index >> self.radix;
        let slot = self.root_slot(index, guard_mismatch);
        if !self.single_level {
            // SAFETY: The caller keeps reachable nodes alive. Single-level and multilevel lookups
            // use the same root.
            return unsafe { find_nested_slot::<C>(self.root, path) };
        }
        if guard_mismatch != 0 { ptr::null_mut() } else { slot }
    }

    /// Look up two capability paths under the same node, sharing a primary or multiple-level
    /// judgment.
    /// Return two null pointers if any path lookup fails.
    ///
    /// # Safety
    ///
    /// Keep the root and all reachable slot tables alive with a valid layout throughout the lookup.
    #[inline(always)]
    pub(crate) unsafe fn find_slot_pair(
        &self,
        first: u64,
        second: u64,
    ) -> (*mut CapabilitySlot, *mut CapabilitySlot) {
        let prefix = self.guard << self.radix;
        let first_index = first ^ prefix;
        let second_index = second ^ prefix;
        let guard_mismatch = (first_index | second_index) >> self.radix;
        let first_slot = self.root_slot(first_index, guard_mismatch);
        let second_slot = self.root_slot(second_index, guard_mismatch);
        if self.single_level {
            if guard_mismatch != 0 {
                return (ptr::null_mut(), ptr::null_mut());
            }
            return (first_slot, second_slot);
        }
        // SAFETY: The caller keeps the root and reachable nodes alive.
        unsafe {
            let first_slot = find_nested_slot::<C>(self.root, first);
            if first_slot.is_null() {
                return (ptr::null_mut(), ptr::null_mut());
            }
            let second_slot = find_nested_slot::<C>(self.root, second);
            if second_slot.is_null() {
                (ptr::null_mut(), ptr::null_mut())
            } else {
                (first_slot, second_slot)
            }
        }
    }

    /// Parse the complete capability address, retaining detailed lookup errors.
    ///
    /// # Safety
    ///
    /// Keep the root and all reachable slot tables alive with a valid layout throughout the lookup.
    #[inline(always)]
    pub(crate) unsafe fn resolve_cptr(
        &self,
        path: u64,
        exact: bool,
    ) -> result::Result<*mut CapabilitySlot, LookupError> {
        let index = path ^ (self.guard << self.radix);
        let guard_mismatch = index >> self.radix;
        let slot = self.root_slot(index, guard_mismatch);
        if !self.single_level {
            // SAFETY: Level-1 lookup and layered lookup use the same effective root.
            return unsafe {
                walk_cspace::<C, _>(self.root, path, CAP_ADDRESS_BITS, exact, Ok, Err)
            };
        }
        if guard_mismatch == 0 {
            Ok(slot)
        } else {
            let data = CNodeCap::decode_guard(self.root);
            Err(LookupError::GuardMismatch {
                bits_left: CAP_ADDRESS_BITS.truncate(),
                guard_bits: data.guard_size().truncate(),
                guard: self.guard,
            })
        }
    }
}

#[inline(always)]
unsafe fn find_nested_slot<C: KernelConfig>(root: &RawCap, path: u64) -> *mut CapabilitySlot {
    // SAFETY: The caller keeps all reachable nodes alive. Success returns a validated slot.
    unsafe {
        walk_cspace::<C, _>(root, path, CAP_ADDRESS_BITS, false, |slot| slot, |_| ptr::null_mut())
    }
}

/// Slow-path `CSpace` addressing supporting exact depth as required by `CNode` methods.
///
/// # Errors
///
/// Return the full guard, depth, and missing root node error.
///
/// # Safety
///
/// The root and all reachable `CNode` must satisfy the slot table validity requirements of
/// [`CNodeCap::new_cnode`].
#[inline(always)]
pub(crate) unsafe fn resolve_slot_at_depth<C: KernelConfig>(
    root: &RawCap,
    path: u64,
    depth: u64,
    exact: bool,
    source: bool,
) -> Result<*mut CapabilitySlot> {
    if !(1..=CAP_ADDRESS_BITS).contains(&depth) {
        return Err(InvocationError::range(1, CAP_ADDRESS_BITS));
    }
    // SAFETY: The caller keeps the root and reachable slots alive. The depth has been checked.
    let result = unsafe {
        if depth == CAP_ADDRESS_BITS {
            CSpaceLookup::<C>::new(root).resolve_cptr(path, exact)
        } else {
            walk_cspace::<C, _>(root, path, depth, exact, Ok, Err)
        }
    };
    result.map_err(|reason| InvocationError::Lookup { source, reason })
}

unsafe fn walk_cspace<C: KernelConfig, T>(
    root: &RawCap,
    path: u64,
    depth: u64,
    exact: bool,
    found: impl FnOnce(*mut CapabilitySlot) -> T,
    failed: impl FnOnce(LookupError) -> T,
) -> T {
    let Some(mut cnode) = CNodeCap::checked_from(root) else {
        return failed(LookupError::InvalidRoot);
    };
    let mut remaining = depth;
    loop {
        let data = cnode.guard_data();
        let guard_bits = data.guard_size();
        let radix = cnode.radix();
        if guard_bits > remaining
            || (guard_bits != 0
                && (path >> (remaining - guard_bits)) & mask(guard_bits) != data.guard())
        {
            return failed(LookupError::GuardMismatch {
                bits_left: remaining.truncate(),
                guard_bits: guard_bits.truncate(),
                guard: data.guard(),
            });
        }
        if radix == 0 || guard_bits + radix > remaining {
            return failed(LookupError::DepthMismatch {
                bits_left: remaining.truncate(),
                required_bits: (guard_bits + radix).truncate(),
            });
        }
        // First verify node type, guard, and depth, then use the capability's address along with
        // the user-provided slot number.
        arch::speculation_barrier();
        remaining -= guard_bits + radix;
        let index = arch::word_to_usize((path >> remaining) & mask(radix));
        // SAFETY: Radix limits slot indices. Validity of CNode stored is guaranteed by the caller.
        let slot = unsafe { cnode.slots::<C>().add(index) };
        if remaining == 0 {
            return found(slot);
        }
        // SAFETY: Slot points to the valid capability slot of the previous row that
        // has already been checked.
        let raw = unsafe { &(*slot).cap };
        let Some(next) = CNodeCap::checked_from(raw) else {
            if exact {
                return failed(LookupError::DepthMismatch {
                    bits_left: remaining.truncate(),
                    required_bits: 0,
                });
            }
            return found(slot);
        };
        cnode = next;
    }
}

const fn mask(bits: u64) -> u64 {
    u64::MAX >> (u64::BITS as u64 - bits)
}

const _: () = {
    assert!(size_of::<MdbNode>() == usize::SZ_16);
    assert!(offset_of!(MdbNode, previous) == 0);
    assert!(offset_of!(MdbNode, next_flags) == usize::SZ_8);
    assert!(size_of::<CapabilitySlot>() == usize::SZ_32);
    assert!(align_of::<CapabilitySlot>() == usize::SZ_8);
    assert!(offset_of!(CapabilitySlot, cap) == 0);
    assert!(offset_of!(CapabilitySlot, mdb) == usize::SZ_16);
};

#[cfg(test)]
mod tests {
    use moa_uapi::{CAP_ADDRESS_BITS, CapData, CapRights, LookupError, PhysAddr};

    use super::CSpaceLookup;
    use crate::object::CNodeCap;

    mod config {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/board.rs"));
    }

    use config::TestBoard;

    #[test]
    fn full_root_guard_mismatch_and_guard_replacement() {
        // SAFETY: This test only traverses the guard failure branch and
        // does not access slot storage.
        unsafe {
            let root =
                CNodeCap::new_cnode(PhysAddr::from(0), CapData::cnode(7, 60), CapRights::ALL, 4);
            let lookup = CSpaceLookup::<TestBoard>::new(root.as_raw());
            assert!(lookup.single_level);
            assert!(lookup.find_slot(8 << 4).is_null());
            assert_eq!(
                lookup.resolve_cptr(8 << 4, false),
                Err(LookupError::GuardMismatch {
                    bits_left: CAP_ADDRESS_BITS.truncate(),
                    guard_bits: 60,
                    guard: 7,
                }),
            );
            let pair = lookup.find_slot_pair(7 << 4, 8 << 4);
            assert!(pair.0.is_null() && pair.1.is_null());
            let shortened = root.with_guard(CapData::cnode(7, 59)).unwrap();
            assert!(!CSpaceLookup::<TestBoard>::new(&shortened).single_level);
            let restored =
                CNodeCap::unchecked_from(&shortened).with_guard(CapData::cnode(9, 60)).unwrap();
            assert!(CSpaceLookup::<TestBoard>::new(&restored).single_level);
        }
    }
}
