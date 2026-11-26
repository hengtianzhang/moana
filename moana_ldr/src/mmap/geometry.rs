//! 4 KiB 粒度下的页表尺寸与各级表项的地址覆盖范围。

use core::mem::size_of;

use moa_sizes::Sizes;

pub(crate) const PAGE_SIZE: u64 = u64::SZ_4K;
pub(crate) const ENTRY_SIZE: u64 = size_of::<u64>() as u64;
pub(crate) const ENTRIES: usize = (PAGE_SIZE / ENTRY_SIZE) as usize;
pub(crate) const PMD_BLOCK_SIZE: u64 = u64::SZ_2M;
pub(super) const PMD_CONTIGUOUS_SIZE: u64 = u64::SZ_32M;
pub(crate) const PUD_BLOCK_SIZE: u64 = u64::SZ_1G;
pub(crate) const PGD_WINDOW_SIZE: u64 = ENTRIES as u64 * PUD_BLOCK_SIZE;
