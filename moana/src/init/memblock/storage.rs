// SPDX-License-Identifier: Apache-2.0
//! Prepare resident objects and data tables using the boot allocator.

use core::{ptr, slice};

use super::{Memblock, Result};
use crate::arch;
use crate::config::KernelConfig;

/// Allocate zeroed and type-aligned RAM storage for the startup object.
///
/// # Safety
///
/// The RAM window must be installed, and the allocation region must be kept
/// exclusive during object lifetime.
#[moa_sec_macros::init]
pub(crate) unsafe fn allocate<C: KernelConfig, T>(
    memblock: &mut Memblock,
    bytes: u64,
    align: u64,
) -> Result<*mut T> {
    let pa = memblock.alloc(bytes, align.max(align_of::<T>() as u64))?;
    let address = arch::phys_to_virt::<C>(pa);
    // SAFETY: The caller has installed the RAM window. This core exclusively holds the bytes
    // allocated by memblock.
    unsafe {
        ptr::write_bytes(address as *mut u8, 0, arch::word_to_usize(bytes));
    }
    Ok(address as *mut T)
}

/// Copy the startup table to this core's resident RAM.
///
/// # Safety
///
/// RAM window must be installed, entry must occupy storage. Allocation region must be retained
/// until this kernel stops using it.
#[moa_sec_macros::init]
pub(crate) unsafe fn copy_boot_table<C: KernelConfig, T: Copy + 'static>(
    memblock: &mut Memblock,
    table: &[T],
) -> Result<&'static [T]> {
    if table.is_empty() {
        return Ok(&[]);
    }
    let storage = memblock.alloc(size_of_val(table) as u64, align_of::<T>() as u64)?;
    let dest = arch::phys_to_virt_ptr::<C, T>(storage);
    // SAFETY: Memblock retains resident memory disjoint from the boot table, copying it such that
    // access is shared for reads only.
    unsafe {
        dest.copy_from_nonoverlapping(table.as_ptr(), table.len());
        Ok(slice::from_raw_parts(dest, table.len()))
    }
}
