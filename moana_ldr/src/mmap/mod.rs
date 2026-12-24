//! Loader address mapping and page table construction.

mod descriptor;
mod device;
mod kernel;
mod layout;
mod pud;

pub(crate) use descriptor::{BOOT_MM_DEVICEFLAGS, BOOT_MM_NORMALFLAGS};
pub(crate) use device::{BOOT_MMIO_OFFSET, phys_to_device_virt};
pub(crate) use kernel::{Ttbr1Tables, write_kernel_ttbr0, write_kernel_ttbr1};
pub(crate) use layout::{contiguous_end, phys_ranges};
pub(crate) use pud::{count_pud_tables, map_pud_blocks};
