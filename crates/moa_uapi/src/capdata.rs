// SPDX-License-Identifier: Apache-2.0
//! Badge used for capability operations and `CNode` guard encoding.

use moa_types::newtype;

use crate::Badge;

newtype! {
    /// capability's extended data, occupying one 64-bit message word, with interpretation
    /// determined by the type of the capability being operated on.
    ///
    /// Endpoints and Notifications use the full badge value. `CNode` uses a guard and `guard_size`.
    /// The constructor only encodes fields and does not verify object type, current badge, or
    /// `CNode` slot count. These checks are performed by the corresponding capability operations.
    /// `from` preserves the full integer.
    pub struct CapData(u64);
}

impl CapData {
    /// The bit width of the `guard_size` field in `CNode`.
    pub const GUARD_SIZE_BITS: u32 = 6;
    /// Maximum value that the guard field can encode.
    pub const MAX_GUARD: u64 = (1 << (u64::BITS - Self::GUARD_SIZE_BITS)) - 1;
    /// Maximum value that the `guard_size` field can encode.
    pub const MAX_GUARD_SIZE: u64 = 63;

    /// Construct additional data with a complete 64-bit badge.
    #[inline(always)]
    pub const fn badge(badge: Badge) -> Self {
        Self::from(badge.value())
    }

    /// Encode `CNode` guard, bits 63–6 for guard, bits 5–0 for `guard_size`.
    ///
    /// Each field retains only the lower bits within its own bit width, does not affect adjacent
    /// fields, and performs no runtime assertions.
    /// When installing kernel guards, the low bits of the guard are truncated according to
    /// `guard_size`, and the sum of `guard_size` and the slot index bit width must not exceed
    /// [`CAP_ADDRESS_BITS`](crate::CAP_ADDRESS_BITS).
    #[inline]
    pub const fn cnode(guard: u64, guard_size: u64) -> Self {
        Self::from((guard << Self::GUARD_SIZE_BITS) | (guard_size & Self::MAX_GUARD_SIZE))
    }

    /// Read the 58-bit guard from the encoded data in `CNode` format without further truncation
    /// based on `guard_size`.
    #[inline(always)]
    pub const fn guard(self) -> u64 {
        self.value() >> Self::GUARD_SIZE_BITS
    }

    /// Read `guard_size` in `CNode` format, ranging from 0 to 63.
    #[inline(always)]
    pub const fn guard_size(self) -> u64 {
        self.value() & Self::MAX_GUARD_SIZE
    }
}
