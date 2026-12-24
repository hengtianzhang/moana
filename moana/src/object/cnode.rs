// SPDX-License-Identifier: Apache-2.0
//! `CNode` capability encoding, guard, and fixed slot operations.

use moa_uapi::{CAP_ADDRESS_BITS, CNodeOp, CapData, CapRights, ErrorCode, LookupError, PhysAddr};

use super::EndpointCap;
use crate::config::KernelConfig;
use crate::kernel::{
    Cap, CapabilityKind, CapabilitySlot, KernelState, RawCap, mask_rights, resolve_slot_at_depth,
    update_data,
};
use crate::syscall::{Invocation, InvocationError, Result};

/// A capability pointing to the capability slot table.
pub(crate) type CNodeCap = Cap<{ CapabilityKind::CNode }>;

impl CNodeCap {
    const RADIX_MASK: u8 = 0x3f;
    const FULL_ADDRESS: u8 = 1 << 6;

    #[inline(always)]
    const fn full_address_flag(radix: u64, guard_size: u64) -> u8 {
        if radix + guard_size == CAP_ADDRESS_BITS { Self::FULL_ADDRESS } else { 0 }
    }

    #[inline(always)]
    pub(crate) const fn covers_full_address(raw: &RawCap) -> bool {
        raw.has_kind_flag(CapabilityKind::CNode, Self::FULL_ADDRESS)
    }

    /// # Safety
    ///
    /// The address must point to a live slot table, and the radix must match the table size.
    /// The sum of `guard_size` and radix must fit within the capability address bit width.
    pub(crate) const unsafe fn new_cnode(
        physical: PhysAddr,
        guard: CapData,
        rights: CapRights,
        radix: u8,
    ) -> Self {
        let radix = radix & Self::RADIX_MASK;
        let private = radix | Self::full_address_flag(radix as u64, guard.guard_size());
        // SAFETY: The caller guarantees the slot table, bit count, and guard along
        // with permissions are valid.
        unsafe { Self::new(rights, private, physical, guard.value()) }
    }

    /// Extract the slot index width to check alongside the type during single-level lookup.
    #[inline(always)]
    pub(crate) const fn decode_radix(raw: &RawCap) -> u64 {
        (raw.meta_private() & Self::RADIX_MASK) as u64
    }

    #[inline(always)]
    pub(crate) const fn decode_guard(raw: &RawCap) -> CapData {
        CapData::from(raw.data())
    }

    /// Read the base-2 logarithm of the number of children in a `CNode`.
    #[inline(always)]
    pub(crate) const fn radix(&self) -> u64 {
        Self::decode_radix(self.as_raw())
    }

    #[inline(always)]
    pub(crate) const fn guard_data(&self) -> CapData {
        Self::decode_guard(self.as_raw())
    }

    #[inline(always)]
    pub(crate) const fn slots<C: KernelConfig>(&self) -> *mut CapabilitySlot {
        self.as_raw().pointer::<C, _>()
    }

    /// Verify and set the guard for this capability.
    pub(crate) const fn with_guard(&self, guard: CapData) -> Result<RawCap> {
        let guard_size = guard.guard_size();
        let radix = self.radix();
        if guard_size + radix > CAP_ADDRESS_BITS {
            return Err(InvocationError::new(ErrorCode::IllegalOperation));
        }
        let mask = if guard_size == 0 { 0 } else { u64::MAX >> (u64::BITS as u64 - guard_size) };
        let data = CapData::cnode(guard.guard() & mask, guard_size);
        let flag = Self::full_address_flag(radix, guard_size);
        // SAFETY: The guard has been verified against the radix of this slot table, and the object
        // address and permissions remain valid.
        Ok(unsafe { self.as_raw().with_private_data(Self::FULL_ADDRESS, flag, data.value()) })
    }
}

impl KernelState {
    pub(crate) unsafe fn invoke_cnode<C: KernelConfig>(
        &mut self,
        invocation: &Invocation,
    ) -> Result<()> {
        // SAFETY: All slots undergo precise depth lookup. Fixed-slot operations are submitted after
        // all checks are completed.
        unsafe {
            let op = CNodeOp::try_from(invocation.label)
                .ok_or_else(|| InvocationError::new(ErrorCode::IllegalOperation))?;
            invocation.require(2, 0)?;
            let dest = resolve_slot_at_depth::<C>(
                &(*invocation.slot).cap,
                invocation.word(0),
                invocation.word(1),
                true,
                false,
            )?;
            let words = match op {
                CNodeOp::Delete => return self.delete_slot::<C>(invocation.thread, dest),
                CNodeOp::Revoke => {
                    while !(*dest).cap.is_empty() {
                        let child = Self::first_child(dest);
                        if child.is_null() {
                            break;
                        }
                        self.delete_slot::<C>(invocation.thread, child)?;
                        self.preemption_point::<C>(invocation.thread)?;
                    }
                    return Ok(());
                },
                CNodeOp::CancelBadgedSends => {
                    let cap = &(*dest).cap;
                    if !cap.permits(CapabilityKind::Endpoint, CapRights::ALL) {
                        return Err(InvocationError::new(ErrorCode::IllegalOperation));
                    }
                    let cap = EndpointCap::unchecked_from(cap);
                    return self.cancel_badged_sends::<C>(
                        invocation.thread,
                        cap.endpoint::<C>(),
                        cap.badge(),
                    );
                },
                CNodeOp::Rotate => return Self::rotate_invocation::<C>(invocation, dest),
                CNodeOp::Move => 4,
                CNodeOp::Copy | CNodeOp::Mutate => 5,
                CNodeOp::Mint => 6,
            };
            invocation.require(words, 1)?;
            if !(*dest).cap.is_empty() {
                return Err(InvocationError::new(ErrorCode::DeleteFirst));
            }
            let source = resolve_slot_at_depth::<C>(
                invocation.cap(0),
                invocation.word(2),
                invocation.word(3),
                true,
                true,
            )?;
            let source_cap = &(*source).cap;
            require_source(source_cap)?;
            if matches!(op, CNodeOp::Copy | CNodeOp::Mint) {
                let mut cap = mask_rights(source_cap, CapRights::from(invocation.word(4)));
                if op == CNodeOp::Mint {
                    cap = update_data(&cap, invocation.word(5), false)?;
                }
                let cap = Self::derive_cap(source, &cap)?;
                Self::insert_cap(source, dest, cap);
            } else {
                let cap = if op == CNodeOp::Mutate {
                    update_data(source_cap, invocation.word(4), true)?
                } else {
                    *source_cap
                };
                Self::move_cap(source, dest, cap);
            }
            Ok(())
        }
    }

    unsafe fn rotate_invocation<C: KernelConfig>(
        invocation: &Invocation,
        dest: *mut CapabilitySlot,
    ) -> Result<()> {
        // SAFETY: Dest is validated. The other two slots complete lookup and alias checking before
        // updating data and MDB.
        unsafe {
            invocation.require(8, 2)?;
            let pivot = resolve_slot_at_depth::<C>(
                invocation.cap(0),
                invocation.word(3),
                invocation.word(4),
                true,
                true,
            )?;
            let source = resolve_slot_at_depth::<C>(
                invocation.cap(1),
                invocation.word(6),
                invocation.word(7),
                true,
                true,
            )?;
            let pivot_cap = &(*pivot).cap;
            let source_cap = &(*source).cap;
            require_source(pivot_cap)?;
            require_source(source_cap)?;
            if pivot == source || pivot == dest {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
            if dest != source && !(*dest).cap.is_empty() {
                return Err(InvocationError::new(ErrorCode::DeleteFirst));
            }
            let pivot_cap = update_data(pivot_cap, invocation.word(2), true)?;
            let source_cap = update_data(source_cap, invocation.word(5), true)?;
            if source == dest {
                Self::swap_caps(pivot, source);
                (*dest).cap = pivot_cap;
                (*pivot).cap = source_cap;
            } else {
                Self::move_cap(pivot, dest, pivot_cap);
                Self::move_cap(source, pivot, source_cap);
            }
            Ok(())
        }
    }
}

const fn require_source(cap: &RawCap) -> Result<()> {
    if cap.is_empty() {
        Err(InvocationError::Lookup {
            source: true,
            reason: LookupError::MissingCapability { bits_left: 0 },
        })
    } else if cap.is_kind(CapabilityKind::RetypeReservation)
        || cap.is_kind(CapabilityKind::IpcCleanup)
    {
        Err(InvocationError::new(ErrorCode::IllegalOperation))
    } else {
        Ok(())
    }
}
