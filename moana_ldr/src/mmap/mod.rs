//! 加载器的地址映射与页表几何。

mod descriptor;
mod device;
mod geometry;
mod kernel;
mod layout;

pub(crate) use descriptor::{BOOT_MM_DEVICEFLAGS, BOOT_MM_NORMALFLAGS, DESC_TABLE, MAIR_ATTR};
pub(crate) use device::{BOOT_MMIO_OFFSET, phys_to_device_virt};
pub(crate) use geometry::{ENTRY_SIZE, PAGE_SIZE, PMD_BLOCK_SIZE, PUD_BLOCK_SIZE};
pub(crate) use kernel::write_kernel_tables;
pub(crate) use layout::{BootMappings, phys_ranges};
