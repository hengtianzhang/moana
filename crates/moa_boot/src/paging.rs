// SPDX-License-Identifier: Apache-2.0
//! The loader and kernel share the `AArch64` page table size and translation control bits.

use moa_sizes::Sizes;

const PTE_SIZE: u64 = size_of::<u64>() as u64;

/// Stage 1 page table granularity, in bytes.
pub const PAGE_SIZE: u64 = u64::SZ_4K;
/// The number of descriptor entries in a complete page table.
pub const PT_ENTRIES: usize = (PAGE_SIZE / PTE_SIZE) as usize;

/// Number of bytes covered by a single PMD table entry, also the PMD block size.
pub const PMD_SIZE: u64 = PAGE_SIZE * PT_ENTRIES as u64;
/// The number of bytes covered by a single PUD table entry, also the PUD block size.
pub const PUD_SIZE: u64 = PMD_SIZE * PT_ENTRIES as u64;
/// Number of bytes covered by a single PGD table entry.
pub const PGD_SIZE: u64 = PUD_SIZE * PT_ENTRIES as u64;

/// Number of bytes covered by a group of 16 PMD blocks using contiguous hints.
pub const PMD_CONT_SIZE: u64 = 16 * PMD_SIZE;

/// After `TCR_EL1.EPD0` is set, traversal of the page table via `TTBR0_EL1` is disallowed.
pub const TCR_EPD0: u64 = 1 << 7;
/// After `TCR_EL1.EPD1` is set, traversal of the page table via `TTBR1_EL1` is disallowed.
pub const TCR_EPD1: u64 = 1 << 23;
