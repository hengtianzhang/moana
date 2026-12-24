//! Block attributes used by the loader for startup mapping.

use moa_boot::{
    DESC_AF, DESC_BLOCK, DESC_DEVICE_NGNRE, DESC_INNER_SHAREABLE, DESC_NORMAL, DESC_PXN, DESC_UXN,
};

/// Descriptor attributes for Normal memory region during startup, using `MAIR_EL1.Attr4`.
pub(crate) const BOOT_MM_NORMALFLAGS: u64 =
    DESC_BLOCK | DESC_INNER_SHAREABLE | DESC_AF | DESC_NORMAL;
/// Descriptor attributes for Device memory blocks during startup use
/// `MAIR_EL1.Attr1`'s `Device-nGnRE`.
pub(crate) const BOOT_MM_DEVICEFLAGS: u64 =
    DESC_BLOCK | DESC_INNER_SHAREABLE | DESC_AF | DESC_DEVICE_NGNRE | DESC_PXN | DESC_UXN;
