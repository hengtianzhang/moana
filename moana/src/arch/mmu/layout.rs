// SPDX-License-Identifier: Apache-2.0
//! Kernel TTBR1's RAM linear mapping window and device window.

use moa_boot::PAGE_SIZE;
use moa_uapi::PhysAddr;

use crate::arch;
use crate::config::KernelConfig;

/// Virtual address of the board-level physical base within the Device window.
pub(crate) const DEVICE_VIRT_BASE: u64 = 0xffff_4000_0000_0000;
/// Virtual address within the RAM window of the board-level physical base address.
pub(crate) const RAM_VIRT_BASE: u64 = 0xffff_8000_0000_0000;

/// Number of bytes in the device window.
pub(crate) const DEVICE_WINDOW_SIZE: u64 = RAM_VIRT_BASE - DEVICE_VIRT_BASE;
/// Number of available bytes in the RAM window. Reserves the last page to enable representation of
/// the virtual end address of the interval.
pub(crate) const RAM_WINDOW_SIZE: u64 = u64::MAX - RAM_VIRT_BASE + 1 - PAGE_SIZE;

/// Convert a RAM physical address to a linear mapping virtual address.
#[inline]
pub(crate) const fn phys_to_virt<C: KernelConfig>(phys: PhysAddr) -> u64 {
    let offset = const { RAM_VIRT_BASE - C::PHYS_BASE.value() };
    offset + phys.value()
}

/// Convert RAM physical address to a linear mapping pointer.
#[inline(always)]
pub(crate) const fn phys_to_virt_ptr<C: KernelConfig, T>(phys: PhysAddr) -> *mut T {
    phys_to_virt::<C>(phys) as *mut T
}

/// Convert a virtual address within the RAM linear mapping window to a physical address.
#[inline]
pub(crate) const fn virt_to_phys<C: KernelConfig>(virt: u64) -> PhysAddr {
    let offset = const { RAM_VIRT_BASE - C::PHYS_BASE.value() };
    PhysAddr::from(virt - offset)
}

/// Convert MMIO physical address to device window virtual address.
#[inline]
pub(crate) const fn phys_to_device<C: KernelConfig>(phys: PhysAddr) -> usize {
    let offset = const { DEVICE_VIRT_BASE - C::PHYS_BASE.value() };
    arch::word_to_usize(offset + phys.value())
}

const _: () = {
    assert!(RAM_VIRT_BASE + RAM_WINDOW_SIZE == u64::MAX - (PAGE_SIZE - 1));
};
