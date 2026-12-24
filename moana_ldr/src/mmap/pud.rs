//! `TTBR0`'s 1 GiB block mapping and PUD page count calculation.

use moa_align::align_down;
use moa_boot::{DESC_TABLE, PAGE_SIZE, PGD_SIZE, PT_ENTRIES, PUD_SIZE};
use moa_uapi::PhysRange;

/// Mark PGD entries for interval hits, return the number of newly allocated PUD pages. Offset must
/// be aligned to 1 GiB.
pub(crate) const fn count_pud_tables(
    mut ranges: &[PhysRange],
    offset: u64,
    used: &mut [bool; PT_ENTRIES],
) -> u64 {
    let mut count = 0;
    while let Some((range, rest)) = ranges.split_first() {
        assert!(!range.is_empty(), "cannot map an empty physical range");
        let first = range.start.value().wrapping_add(offset);
        let last = (range.end.value() - 1).wrapping_add(offset);
        assert!(last < PGD_SIZE * PT_ENTRIES as u64, "PUD mapping exceeds TTBR0 address width");
        let mut slot = (first / PGD_SIZE) as usize;
        let last_slot = (last / PGD_SIZE) as usize;
        while slot <= last_slot {
            if !used[slot] {
                used[slot] = true;
                count += 1;
            }
            slot += 1;
        }
        ranges = rest;
    }
    count
}

/// Align physical regions outward to 1 GiB and map them, with intervals
/// sharing PUD under the same PGD.
///
/// # Safety
///
/// Virtual addresses must lie within the 48-bit low address space, with offsets aligned to 1 GiB.
/// PGD must be zeroed or contain only previously established PUD. All page tables must be aligned,
/// writable, exclusive, and not enabled. The allocation region must be able to accommodate the
/// newly allocated PUD; `clear_pud` must zero out the provided page.
pub(crate) unsafe fn map_pud_blocks(
    pgd: u64,
    ranges: &[PhysRange],
    offset: u64,
    flags: u64,
    allocated_end: &mut u64,
    clear_pud: impl Fn(u64),
) {
    for range in ranges {
        let mut phys = align_down(range.start.value(), PUD_SIZE);
        while phys < range.end.value() {
            let virt = phys.wrapping_add(offset);
            let root_slot = (virt / PGD_SIZE) as usize;
            let block_index = ((virt / PUD_SIZE) % PT_ENTRIES as u64) as usize;
            // SAFETY: Virtual addresses are confined to the TTBR0 range, PGD is zeroed out, and the
            // current translation is not yet enabled.
            unsafe {
                let pgd_entry = (pgd as *mut u64).add(root_slot);
                let entry = pgd_entry.read();
                let pud = if entry == 0 {
                    let pud = *allocated_end;
                    *allocated_end += PAGE_SIZE;
                    clear_pud(pud);
                    pgd_entry.write(pud | DESC_TABLE);
                    pud
                } else {
                    align_down(entry, PAGE_SIZE)
                };
                (pud as *mut u64).add(block_index).write(phys | flags);
            }
            phys += PUD_SIZE;
        }
    }
}
