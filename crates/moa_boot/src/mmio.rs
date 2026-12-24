// SPDX-License-Identifier: Apache-2.0
//! Static device register region.

use core::alloc::Layout;
use core::intrinsics::{const_allocate, const_make_global};
use core::ptr::NonNull;
use core::{ptr, slice};

use moa_uapi::PhysRange;

/// Obtain the physical device address ranges to be mapped at boot and runtime from
/// board-level configuration.
pub const trait MmioRanges<Config: ?Sized> {
    /// Evaluates at compile time, returning the full physical register ranges for this device.
    fn mmio_ranges(config: &Config) -> &[PhysRange];
}

/// At compile time, copy each group of MMIO regions in the order they are passed into
/// a single read-only table.
///
/// # Panics
///
/// Triggered when the interval table exceeds the address space, or at runtime
/// when the table is non-empty.
pub const fn const_mmio_table(mut groups: &[&[PhysRange]]) -> &'static [PhysRange] {
    let mut len = 0usize;
    let mut remaining = groups;
    while let Some((group, rest)) = remaining.split_first() {
        len = len.strict_add(group.len());
        remaining = rest;
    }
    if len == 0 {
        return &[];
    }
    let Ok(layout) = Layout::array::<PhysRange>(len) else {
        panic!("MMIO table exceeds address space");
    };
    // SAFETY: Layout provides a non-zero size and valid alignment. A runtime call to this intrinsic
    // results in a null pointer.
    let allocation = unsafe { const_allocate(layout.size(), layout.align()) };
    let allocation =
        NonNull::new(allocation).expect("MMIO table must be built during constant evaluation");
    let ranges = allocation.cast::<PhysRange>().as_ptr();
    // SAFETY: The newly allocated region is large enough to contain all intervals and does not
    // overlap with any source slice. Only after all entries have been written is the allocation
    // region converted to an immutable static dataset.
    unsafe {
        let mut dest = ranges;
        while let Some((group, rest)) = groups.split_first() {
            ptr::copy_nonoverlapping(group.as_ptr(), dest, group.len());
            dest = dest.add(group.len());
            groups = rest;
        }
        const_make_global(allocation.as_ptr());
        slice::from_raw_parts(ranges, len)
    }
}
