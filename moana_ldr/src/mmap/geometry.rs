//! 4 KiB 粒度下的页表尺寸与各级表项的地址覆盖范围。

use core::mem::size_of;

use moa_sizes::Sizes;

pub(crate) const PAGE_SIZE: u64 = u64::SZ_4K;
pub(crate) const ENTRY_SIZE: u64 = size_of::<u64>() as u64;
pub(crate) const PUD_BLOCK_SIZE: u64 = u64::SZ_1G;
pub(super) const PGD_WINDOW_SIZE: u64 = (PAGE_SIZE / ENTRY_SIZE) * PUD_BLOCK_SIZE;
