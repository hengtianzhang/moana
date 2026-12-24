//! Device address translation in the loader.

use moa_uapi::PhysAddr;

pub(crate) static mut BOOT_MMIO_OFFSET: u64 = 0;

/// Convert device physical address to loader's Device mapping.
///
/// `phys` must lie within the physical address range declared by the UART or
/// interrupt controller driver.
///
/// # Safety
///
/// Call after the primary core writes the offset. Other cores must first
/// synchronize with that write.
///
/// # Panics
///
/// A translation overflow occurs when the converted address exceeds the value range of `usize`.
#[inline]
pub(crate) unsafe fn phys_to_device_virt(phys: PhysAddr) -> usize {
    // SAFETY: The primary core writes the offset before entering Rust. It remains
    // read-only during this call.
    let offset = unsafe { BOOT_MMIO_OFFSET };
    let virt = phys.value().wrapping_add(offset);
    usize::try_from(virt).expect("loader Device virtual address exceeds usize")
}
