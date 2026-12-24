// SPDX-License-Identifier: Apache-2.0
//! Virtual memory mapping attributes.

use moa_bitflags::bitflags;

bitflags! {
    /// Page mapping attributes. The kernel ignores unknown bits.
    ///
    /// The attribute is independent of the read and write permissions of
    /// [`CapRights`](crate::CapRights).
    /// Use regular cacheable memory when neither `NOCACHE` nor `DEVICE` is set. These bits are
    /// mutually exclusive.
    /// Ordinary non-cacheable memory remains in the Normal type, while `DEVICE` uses the Device
    /// type, differing in access ordering and speculation rules. Device marking on a Frame does not
    /// automatically select mapping attributes.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
    pub struct VmAttributes: u64 {
        /// Default ordinary cachable memory, no additional execution prohibition.
        const DEFAULT = 0;
        /// Normal non-cacheable memory, using Normal Non-cacheable type.
        const NOCACHE = 1 << 0;
        /// Device memory, using Device-nGnRE type, implicitly non-cacheable, non-executable.
        const DEVICE = 1 << 1;
        /// Prevent user space from executing this page.
        const UXN = 1 << 2;
    }
}
