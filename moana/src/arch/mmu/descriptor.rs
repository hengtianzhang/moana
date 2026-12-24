// SPDX-License-Identifier: Apache-2.0
//! Kernel `AArch64` stage-1 address translation page table descriptors.

use moa_boot::{
    DESC_AF, DESC_BLOCK, DESC_DEVICE_NGNRE, DESC_INNER_SHAREABLE, DESC_NORMAL, DESC_NORMAL_NC,
    DESC_PXN, DESC_TABLE, DESC_TYPE_MASK, DESC_UXN, DESC_VALID, PAGE_SIZE,
};
use moa_types::newtype;
use moa_uapi::{CapRights, VmAttributes};

newtype! {
    /// A 64-bit descriptor in the stage-1 page table of `AArch64`.
    pub(crate) struct Descriptor(u64);
}

impl Descriptor {
    /// EL1 kernel image block that is readable, writable, and executable.
    pub(crate) const KERNEL_BLOCK: Self =
        Self::from(DESC_BLOCK | DESC_AF | DESC_INNER_SHAREABLE | DESC_NORMAL | DESC_UXN);
    /// EL1 readable and writable RAM linear mapping region.
    pub(crate) const RAM_BLOCK: Self = Self::from(Self::KERNEL_BLOCK.value() | DESC_PXN);
    /// EL1 readable and writable device blocks.
    pub(crate) const DEVICE_BLOCK: Self =
        Self::from(DESC_BLOCK | DESC_AF | DESC_DEVICE_NGNRE | DESC_PXN | DESC_UXN);

    const OUTPUT_MASK: u64 = ((1 << 48) - 1) & !(PAGE_SIZE - 1);
    const USER: u64 = 1 << 6;
    const READ_ONLY: u64 = 1 << 7;
    const NOT_GLOBAL: u64 = 1 << 11;

    pub(crate) const fn table(physical: u64) -> Self {
        Self::from(physical | DESC_TABLE)
    }

    pub(crate) const fn with_output(self, physical: u64) -> Self {
        Self::from((self.value() & !Self::OUTPUT_MASK) | physical)
    }

    /// Construct user pages or blocks. Device and Normal Non-cacheable use different MAIR slots.
    pub(crate) const fn user(
        physical: u64,
        bits: u32,
        rights: CapRights,
        attributes: VmAttributes,
    ) -> Option<Self> {
        let device = attributes.contains(VmAttributes::DEVICE);
        let uncached = attributes.contains(VmAttributes::NOCACHE);
        if device && uncached {
            return None;
        }
        let kind = Self::leaf_kind(bits);
        let memory = if device {
            DESC_DEVICE_NGNRE
        } else if uncached {
            DESC_NORMAL_NC | DESC_INNER_SHAREABLE
        } else {
            DESC_NORMAL | DESC_INNER_SHAREABLE
        };
        let mut flags = kind | memory | DESC_AF | DESC_PXN | Self::NOT_GLOBAL;
        if rights.contains(CapRights::READ) {
            flags |= Self::USER;
        }
        if !rights.contains(CapRights::READ) || !rights.contains(CapRights::WRITE) {
            flags |= Self::READ_ONLY;
        }
        if device || attributes.contains(VmAttributes::UXN) {
            flags |= DESC_UXN;
        }
        Some(Self::from(physical | flags))
    }

    const fn leaf_kind(bits: u32) -> u64 {
        if bits == PAGE_SIZE.ilog2() { DESC_TABLE } else { DESC_BLOCK }
    }

    pub(crate) const fn matches_leaf(self, bits: u32, physical: u64) -> bool {
        self.value() & (Self::OUTPUT_MASK | DESC_TYPE_MASK) == physical | Self::leaf_kind(bits)
    }

    pub(crate) const fn output(self) -> u64 {
        self.value() & Self::OUTPUT_MASK
    }

    pub(crate) const fn valid(self) -> bool {
        self.value() & DESC_VALID != 0
    }

    pub(crate) const fn is_table(self, bits: u32) -> bool {
        bits > PAGE_SIZE.ilog2() && self.value() & DESC_TYPE_MASK == DESC_TABLE
    }

    pub(crate) const fn user_writable(self) -> bool {
        self.value() & (Self::USER | Self::READ_ONLY) == Self::USER
    }

    pub(crate) const fn device(self) -> bool {
        self.value() & (7 << 2) == DESC_DEVICE_NGNRE
    }
}

#[cfg(test)]
mod tests {
    use moa_boot::DESC_UXN;
    use moa_uapi::{CapRights, VmAttributes};

    use super::Descriptor;

    #[test]
    fn descriptor_permissions_and_memory_types() {
        let read =
            Descriptor::user(0x60000000, 12, CapRights::READ, VmAttributes::DEFAULT).unwrap();
        assert_eq!(
            read.value() & (Descriptor::USER | Descriptor::READ_ONLY),
            Descriptor::USER | Descriptor::READ_ONLY
        );
        let write =
            Descriptor::user(0x60000000, 12, CapRights::WRITE, VmAttributes::DEFAULT).unwrap();
        assert_eq!(write.value() & Descriptor::USER, 0);
        assert_ne!(write.value() & Descriptor::READ_ONLY, 0);
        let io = Descriptor::user(0x09000000, 12, CapRights::ALL, VmAttributes::DEVICE).unwrap();
        assert_ne!(io.value() & DESC_UXN, 0);
        assert_eq!((io.value() >> 2) & 7, 1);
        let nc = Descriptor::user(0x60000000, 21, CapRights::ALL, VmAttributes::NOCACHE).unwrap();
        assert_eq!((nc.value() >> 2) & 7, 2);
        assert_eq!(nc.value() & 3, 1);
        assert!(
            Descriptor::user(
                0,
                12,
                CapRights::ALL,
                VmAttributes::DEVICE.union(VmAttributes::NOCACHE)
            )
            .is_none()
        );
    }
}
