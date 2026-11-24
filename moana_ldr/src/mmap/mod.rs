//! 加载器的地址映射与页表几何。

mod geometry;
mod layout;

pub(crate) use geometry::{ENTRY_SIZE, PAGE_SIZE, PUD_BLOCK_SIZE};
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
pub(crate) use layout::BOOT_MMIO_OFFSET;
pub use layout::{BootMappings, PhysBlocks, phys_to_device_virt};
