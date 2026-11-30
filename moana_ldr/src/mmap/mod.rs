//! 加载器的地址映射与页表几何。

mod descriptor;
mod device;
mod geometry;
mod kernel;
mod layout;
mod pud;

pub(crate) use descriptor::{BOOT_MM_DEVICEFLAGS, BOOT_MM_NORMALFLAGS, MAIR_ATTR};
pub(crate) use device::{BOOT_MMIO_OFFSET, phys_to_device_virt};
pub(crate) use geometry::{ENTRIES, PAGE_SIZE, PMD_BLOCK_SIZE, PUD_BLOCK_SIZE};
pub(crate) use kernel::{Ttbr1Tables, write_kernel_ttbr0, write_kernel_ttbr1};
pub(crate) use layout::{contiguous_end, phys_ranges};
pub(crate) use pud::{count_pud_tables, map_pud_blocks};
