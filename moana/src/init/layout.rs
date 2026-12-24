// SPDX-License-Identifier: Apache-2.0
//! This core's kernel image and boot temporary memory layout.

use core::ptr;

use moa_align::{align_down, align_up};
use moa_boot::{BootInfo, KERNEL_LINK_BASE, PAGE_SIZE};
use moa_uapi::{PhysAddr, PhysRange};

// The kernel linker script provides these image boundaries.
unsafe extern "C" {
    static __init_end: u8;
    static __kernel_end: u8;
    static __text_start: u8;
    static __text_end: u8;
}

/// This core's image window virtual-to-physical address offset.
#[inline(always)]
pub(super) const fn kernel_offset(info: &BootInfo) -> u64 {
    KERNEL_LINK_BASE - info.kernel_phys_base.value()
}

/// Boot info header, trailing table, and loader handoff page table physical range.
#[moa_sec_macros::init]
pub(super) fn bootinfo_range(bootinfo: &BootInfo) -> PhysRange {
    let start = PhysAddr::from(ptr::from_ref(bootinfo).addr() as u64 - kernel_offset(bootinfo));
    PhysRange::from(start, u64::from(bootinfo.byte_len))
}

/// Physical address range of the kernel image.
#[moa_sec_macros::init]
pub(super) fn kernel_image(info: &BootInfo) -> PhysRange {
    PhysRange {
        start: info.kernel_phys_base,
        end: PhysAddr::from((&raw const __kernel_end).addr() as u64 - kernel_offset(info)),
    }
}

/// Physical address range of the kernel initialization section.
#[moa_sec_macros::init]
pub(super) fn kernel_init(info: &BootInfo) -> PhysRange {
    PhysRange {
        start: info.kernel_phys_base,
        end: PhysAddr::from((&raw const __init_end).addr() as u64 - kernel_offset(info)),
    }
}

/// Physical address range of kernel-resident code.
#[moa_sec_macros::init]
pub(super) fn kernel_text(info: &BootInfo) -> PhysRange {
    let offset = kernel_offset(info);
    PhysRange::new(
        (&raw const __text_start).addr() as u64 - offset,
        (&raw const __text_end).addr() as u64 - offset,
    )
}

/// Expand the package range to a full page. The end address must be alignable upward.
#[moa_sec_macros::init]
pub(super) const fn app_package_pages(package: &PhysRange) -> PhysRange {
    if package.is_empty() {
        return *package;
    }
    PhysRange::new(
        align_down(package.start.value(), PAGE_SIZE),
        align_up(package.end.value(), PAGE_SIZE),
    )
}
