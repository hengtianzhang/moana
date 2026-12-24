// SPDX-License-Identifier: Apache-2.0
//! Double-word representation, types, and permission encoding of kernel capabilities.

use core::mem::{offset_of, size_of};
use core::ptr;

use moa_sizes::Sizes;
use moa_types::repr_enum;
use moa_uapi::{CapRights, PhysAddr};

use crate::arch;
use crate::config::KernelConfig;

macro_rules! kernel_cap_kinds {
    ($($(#[$doc:meta])* $name:ident,)+) => {
        repr_enum! {
            /// Kernel capability types, not used as user ABI numbers.
            #[derive(core::marker::ConstParamTy)]
            pub(crate) enum CapabilityKind: u64, start = 1, step = 1 {
                $($name,)+
                /// Wait for internal objects being progressively cleaned up.
                Zombie,
                /// Physical range occupied by the Retype being preempted.
                RetypeReservation,
                /// Wait for IPC waiter's internal capability upon segment cancellation.
                IpcCleanup,
            }
        }
    };
}

moa_uapi::object_capabilities!(kernel_cap_kinds);

/// Kernel capability, fixed to two machine words.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RawCap {
    /// ```text
    /// +--------------+--------------+--------------+----------------------+
    /// | 63        59 | 58        55 | 54        48 | 47                 0 |
    /// |     kind     |    rights    |    private   |    physical address  |
    /// |    5 bits    |    4 bits    |    7 bits    |       48 bits        |
    /// +--------------+--------------+--------------+----------------------+
    /// ```
    meta: u64,
    /// The second machine word explained by the capability type.
    data: u64,
}

impl RawCap {
    const KIND_SHIFT: u32 = 59;
    const KIND_MASK: u64 = 0x1f << Self::KIND_SHIFT;

    const RIGHTS_SHIFT: u32 = 55;
    const RIGHTS_MASK: u64 = CapRights::ALL.value() << Self::RIGHTS_SHIFT;

    const PRIVATE_SHIFT: u32 = 48;
    const PRIVATE_MASK: u64 = 0x7f << Self::PRIVATE_SHIFT;

    const PHYS_MASK: u64 = (1 << Self::PRIVATE_SHIFT) - 1;

    /// A zero-filled empty capability used for initialization.
    pub(crate) const EMPTY: Self = Self { meta: 0, data: 0 };

    #[inline(always)]
    const fn encode_kind(kind: CapabilityKind) -> u64 {
        (kind.value() << Self::KIND_SHIFT) & Self::KIND_MASK
    }

    #[inline(always)]
    const fn encode_rights(rights: CapRights) -> u64 {
        (rights.value() << Self::RIGHTS_SHIFT) & Self::RIGHTS_MASK
    }

    #[inline(always)]
    const fn encode_private(private: u8) -> u64 {
        ((private as u64) << Self::PRIVATE_SHIFT) & Self::PRIVATE_MASK
    }

    /// Encoding capability header and privately defined fields by type.
    ///
    /// # Safety
    ///
    /// The physical address must fit in 48 bits. The private fields, data, and rights must satisfy
    /// the type's invariants. The backing object must remain valid for the
    /// lifetime of the capability.
    #[inline(always)]
    pub(crate) const unsafe fn new(
        kind: CapabilityKind,
        rights: CapRights,
        private: u8,
        physical: PhysAddr,
        data: u64,
    ) -> Self {
        Self {
            meta: Self::encode_kind(kind)
                | Self::encode_rights(rights)
                | Self::encode_private(private)
                | physical.value(),
            data,
        }
    }

    /// Encoding type and permissions. Other fields zeroed.
    ///
    /// # Safety
    ///
    /// Kind must allow private fields to be zero, and rights must satisfy the corresponding type's
    /// authorization constraints.
    #[inline(always)]
    pub(crate) const unsafe fn new_with_rights(kind: CapabilityKind, rights: CapRights) -> Self {
        Self { meta: Self::encode_kind(kind) | Self::encode_rights(rights), data: 0 }
    }

    /// Encode type, permissions, and physical address. Zero out private fields and `data`.
    ///
    /// # Safety
    ///
    /// The address and permissions must satisfy the invariant of the type, and the type must allow
    /// omission of private fields and `data`.
    #[inline(always)]
    pub(crate) const unsafe fn new_with_rights_phys(
        kind: CapabilityKind,
        rights: CapRights,
        physical: PhysAddr,
    ) -> Self {
        // SAFETY: The caller guarantees that the address, permissions, and
        // both zero fields are valid.
        unsafe { Self::new_with_rights_phys_data(kind, rights, physical, 0) }
    }

    /// Encoding type, physical address, and `data`, permissions and private fields zeroed.
    ///
    /// # Safety
    ///
    /// The address and data must satisfy the invariant of the type, and the type must allow
    /// omission of permissions and private fields.
    #[inline(always)]
    pub(crate) const unsafe fn new_with_phys_data(
        kind: CapabilityKind,
        physical: PhysAddr,
        data: u64,
    ) -> Self {
        // SAFETY: The caller guarantees that the address, data, and two zero fields are valid.
        unsafe { Self::new_with_rights_phys_data(kind, CapRights::NONE, physical, data) }
    }

    /// Encoding type, permissions, physical address, and `data`. Private fields zeroed.
    ///
    /// # Safety
    ///
    /// The kind must allow a zero value in the 7-bit private field. The physical address must fit
    /// in 48 bits. The backing object, data, and rights must satisfy the type's invariants.
    #[inline(always)]
    pub(crate) const unsafe fn new_with_rights_phys_data(
        kind: CapabilityKind,
        rights: CapRights,
        physical: PhysAddr,
        data: u64,
    ) -> Self {
        // SAFETY: The caller guarantees that type-private fields and object lifetime are valid.
        unsafe { Self::new(kind, rights, 0, physical, data) }
    }

    /// Update the type-specific `data` word.
    ///
    /// # Safety
    ///
    /// New data must satisfy the invariants of the capability type and preserve the validity of
    /// existing mappings and derived relationships.
    #[must_use]
    #[inline(always)]
    pub(crate) const unsafe fn with_data(&self, data: u64) -> Self {
        Self { meta: self.meta, data }
    }

    /// Update the selected private bits and `data`.
    ///
    /// # Safety
    ///
    /// The updated private fields and data must preserve the capability's invariants and
    /// derivation relationships.
    #[must_use]
    #[inline(always)]
    pub(crate) const unsafe fn with_private_data(&self, mask: u8, bits: u8, data: u64) -> Self {
        let meta = (self.meta & !Self::encode_private(mask)) | Self::encode_private(bits & mask);
        Self { meta, data }
    }

    /// Take the intersection of original permissions and mask.
    #[inline(always)]
    pub(crate) const fn with_masked_rights(&self, mask: CapRights) -> Self {
        Self { meta: self.meta & (!Self::RIGHTS_MASK | Self::encode_rights(mask)), data: self.data }
    }

    /// Decode type bits for fast-path matching of fixed indices.
    #[inline(always)]
    pub(crate) const fn kind_bits(&self) -> u64 {
        self.meta >> Self::KIND_SHIFT
    }

    /// Returns the capability type registered for a given slot. Empty slots and
    /// reserved numbers return `None`.
    #[inline(always)]
    pub(crate) const fn kind(&self) -> Option<CapabilityKind> {
        CapabilityKind::try_from(self.kind_bits())
    }

    #[inline(always)]
    pub(crate) const fn is_kind(&self, kind: CapabilityKind) -> bool {
        self.meta & Self::KIND_MASK == Self::encode_kind(kind)
    }

    #[inline(always)]
    pub(crate) const fn has_kind_flag(&self, kind: CapabilityKind, flag: u8) -> bool {
        let flag = Self::encode_private(flag);
        self.meta & (Self::KIND_MASK | flag) == Self::encode_kind(kind) | flag
    }

    /// Compare by type and physical address, ignoring permissions and private bits.
    #[inline(always)]
    pub(crate) const fn same_object(&self, other: &Self) -> bool {
        (self.meta ^ other.meta) & (Self::KIND_MASK | Self::PHYS_MASK) == 0
    }

    /// Compare the type bit fields in the write slots of two capabilities.
    #[inline(always)]
    pub(crate) const fn same_kind(&self, other: &Self) -> bool {
        (self.meta ^ other.meta) & Self::KIND_MASK == 0
    }

    /// Read the permission bits for this type of interpretation.
    #[inline(always)]
    pub(crate) const fn rights(&self) -> CapRights {
        CapRights::from_truncated(self.meta >> Self::RIGHTS_SHIFT)
    }

    /// Read the 7-bit type-private field from `meta`.
    #[inline(always)]
    pub(crate) const fn meta_private(&self) -> u8 {
        ((self.meta & Self::PRIVATE_MASK) >> Self::PRIVATE_SHIFT) as u8
    }

    /// Read the physical address from `meta[47:0]`.
    #[inline(always)]
    pub(crate) const fn physical_address(&self) -> PhysAddr {
        PhysAddr::from(self.meta & Self::PHYS_MASK)
    }

    /// Restore kernel object pointer. Dereference only after verifying the capability's associated
    /// object type and lifetime.
    #[inline(always)]
    pub(crate) const fn pointer<C: KernelConfig, T>(&self) -> *mut T {
        arch::phys_to_virt_ptr::<C, _>(self.physical_address())
    }

    /// Read the complete badge or other type-specific data.
    #[inline(always)]
    pub(crate) const fn data(&self) -> u64 {
        self.data
    }

    /// Zero out capability header, preserving the original value of `data`.
    #[inline(always)]
    pub(crate) const fn clear(&mut self) {
        self.meta = 0;
    }

    /// An empty slot has a zero `meta` field.
    #[inline(always)]
    pub(crate) const fn is_empty(&self) -> bool {
        self.meta == 0
    }

    /// Simultaneously match capability type encoding and all required permission bits.
    #[inline(always)]
    pub(crate) const fn permits(&self, kind: CapabilityKind, rights: CapRights) -> bool {
        let required = Self::encode_rights(rights);
        self.meta & (Self::KIND_MASK | required) == Self::encode_kind(kind) | required
    }

    /// Endpoints allow sending messages and establishing a Reply call chain.
    #[inline(always)]
    pub(crate) const fn can_call_endpoint(&self) -> bool {
        self.permits(CapabilityKind::Endpoint, CapRights::WRITE)
            && self.rights().allows_reply_chain()
    }
}

/// Kernel capability with compile-time type restriction uses the same layout as
/// the raw value in the slot.
#[repr(transparent)]
#[derive(Debug)]
pub(crate) struct Cap<const KIND: CapabilityKind>(RawCap);

impl<const KIND: CapabilityKind> Cap<KIND> {
    /// Encoding type and permissions. Other fields zeroed.
    ///
    /// # Safety
    ///
    /// The type must allow omission of private fields, and permissions must satisfy the
    /// authorization constraints of the type.
    #[inline(always)]
    pub(crate) const unsafe fn new_with_rights(rights: CapRights) -> Self {
        // SAFETY: The caller guarantees that this type allows zero fields and
        // provides valid permissions.
        Self(unsafe { RawCap::new_with_rights(KIND, rights) })
    }

    /// Encoding already verifies private fields with type checks and public permissions.
    ///
    /// # Safety
    ///
    /// The address must be representable with 48 bits, and private fields, data, and permissions
    /// must satisfy the invariants of this type.
    #[inline(always)]
    pub(crate) const unsafe fn new(
        rights: CapRights,
        private: u8,
        physical: PhysAddr,
        data: u64,
    ) -> Self {
        // SAFETY: The caller guarantees that these fields satisfy the constraints of the
        // specific capability type.
        Self(unsafe { RawCap::new(KIND, rights, private, physical, data) })
    }

    /// Encode permissions and physical address, zero out private fields and `data`.
    ///
    /// # Safety
    ///
    /// The address and permissions must satisfy the invariant of the type, and the type must allow
    /// omission of private fields and `data`.
    #[inline(always)]
    pub(crate) const unsafe fn new_with_rights_phys(rights: CapRights, physical: PhysAddr) -> Self {
        // SAFETY: The caller guarantees that the address, permissions, and
        // both zero fields are valid.
        Self(unsafe { RawCap::new_with_rights_phys(KIND, rights, physical) })
    }

    /// Borrow a capability within a slot during type matching.
    #[inline(always)]
    pub(crate) const fn checked_from(raw: &RawCap) -> Option<&Self> {
        if raw.is_kind(KIND) {
            // SAFETY: Bit comparison confirms the type. The borrow inherits the lifetime from the
            // original capability.
            Some(unsafe { Self::unchecked_from(raw) })
        } else {
            None
        }
    }

    /// Borrow a capability within a slot of a confirmed type.
    ///
    /// # Safety
    ///
    /// The type number of the original capability must equal `KIND`.
    #[inline(always)]
    pub(crate) const unsafe fn unchecked_from(raw: &RawCap) -> &Self {
        // SAFETY: Transparent representation matches the size, alignment, and
        // valid field values of RawCap.
        unsafe { &*ptr::from_ref(raw).cast::<Self>() }
    }

    #[inline(always)]
    pub(crate) const fn as_raw(&self) -> &RawCap {
        &self.0
    }

    #[inline(always)]
    pub(crate) const fn into_raw(self) -> RawCap {
        self.0
    }

    #[inline(always)]
    pub(crate) const fn meta_private(&self) -> u8 {
        self.0.meta_private()
    }

    #[inline(always)]
    pub(crate) const fn rights(&self) -> CapRights {
        self.0.rights()
    }
}

const _: () = {
    assert!(CapabilityKind::IpcCleanup.value() <= RawCap::KIND_MASK >> RawCap::KIND_SHIFT);
    assert!(size_of::<RawCap>() == usize::SZ_16);
    assert!(offset_of!(RawCap, meta) == 0);
    assert!(offset_of!(RawCap, data) == usize::SZ_8);
    assert!(size_of::<Cap<{ CapabilityKind::Frame }>>() == usize::SZ_16);
};

#[cfg(test)]
mod tests {
    use core::ptr;

    use moa_sizes::Sizes;
    use moa_uapi::{CapRights, PhysAddr};

    use super::{Cap, CapabilityKind, RawCap};
    use crate::object::{IpiSignalCap, IrqHandlerCap};

    #[test]
    fn capability_tags_start_at_one_and_empty_has_no_kind() {
        assert_eq!(CapabilityKind::Untyped.value(), 1);
        assert_eq!(CapabilityKind::Tcb.value(), 3);
        assert_eq!(CapabilityKind::PmuControl.value(), 21);
        assert_eq!(CapabilityKind::PmuContext.value(), 22);
        assert_eq!(CapabilityKind::Zombie.value(), 23);
        assert_eq!(RawCap::EMPTY.kind(), None);
        assert!(RawCap::EMPTY.is_empty());
        for meta in [1, RawCap::KIND_MASK] {
            let invalid = RawCap { meta, data: 0 };
            assert_eq!(invalid.kind(), None);
            assert!(!invalid.is_empty());
        }
    }

    #[test]
    fn configuration_preserves_kind_address_data_and_rights() {
        let physical = PhysAddr::from(u64::SZ_4K);
        // SAFETY: This test only verifies bit encoding and does not publish capabilities or
        // simulate dereferencing addresses.
        let (unconfigured, configured) = unsafe {
            (
                IpiSignalCap::new_unconfigured(physical),
                IpiSignalCap::new_configured(physical, 1 << 16, false),
            )
        };
        assert!(configured.as_raw().same_kind(unconfigured.as_raw()));
        assert!(!unconfigured.is_configured());
        assert!(IrqHandlerCap::try_from_configured(configured.as_raw()).is_none());
        assert_eq!(configured.as_raw().physical_address(), physical);
        assert_eq!(configured.as_raw().data(), 1 << 16);
        assert_eq!(unconfigured.rights(), CapRights::NONE);
        assert_eq!(configured.rights(), CapRights::NONE);
        let meta = configured.as_raw().meta;
        assert_eq!(meta >> 59, CapabilityKind::IpiSignal.value());
        assert_eq!((meta >> 55) & 0xf, 0);
        assert_eq!((meta >> 48) & 0x7f, 1 << 6);
        let restricted = configured.as_raw().with_masked_rights(CapRights::NONE);
        assert!(IpiSignalCap::checked_from(&restricted).is_some_and(IpiSignalCap::is_configured));
    }

    #[test]
    fn typed_encoding_reserves_the_header_and_borrows_the_original_storage() {
        type Control = Cap<{ CapabilityKind::AsidControl }>;
        type Frame = Cap<{ CapabilityKind::Frame }>;

        let reserved = CapRights::from(!CapRights::ALL.value());
        // SAFETY: ASID control capability uses only the common field and does not publish the
        // capability during testing.
        let raw = unsafe { Control::new(reserved, 0x80, PhysAddr::from(0), 0) }.into_raw();
        assert_eq!(raw, RawCap { meta: RawCap::encode_kind(CapabilityKind::AsidControl), data: 0 });
        assert_eq!(raw.kind(), Some(CapabilityKind::AsidControl));
        assert_eq!(raw.rights(), CapRights::NONE);
        assert!(Frame::checked_from(&raw).is_none());
        let control = Control::checked_from(&raw).unwrap();
        assert_eq!(control.meta_private(), 0);
        assert_eq!(ptr::from_ref(control).cast::<RawCap>(), ptr::from_ref(&raw));

        let requested = reserved.union(CapRights::WRITE);
        // SAFETY: Check only for encoding. Do not publish capability during testing.
        let cap = unsafe { RawCap::new_with_rights(CapabilityKind::AsidControl, requested) };
        assert!(cap.permits(CapabilityKind::AsidControl, requested));
        assert_eq!(cap.rights(), CapRights::WRITE);
        assert_eq!(cap.with_masked_rights(reserved), raw);
    }
}
