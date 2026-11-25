//! 加载器的地址映射与页表几何。

mod device;
mod geometry;
mod layout;

pub(crate) use device::{BOOT_MMIO_OFFSET, phys_to_device_virt};
pub(crate) use geometry::{ENTRY_SIZE, PAGE_SIZE, PUD_BLOCK_SIZE};
pub(crate) use layout::BootMappings;
