//! Physical memory registration and allocation during boot phase.

mod alloc;
mod error;
mod region;
mod reserve;
mod storage;

pub(super) use alloc::Memblock;

pub(super) use error::{MemBlockError, Result};
pub(super) use region::MemBlockType;
pub(super) use reserve::{init_memblock, reclaim_boot_memory};
pub(super) use storage::{allocate, copy_boot_table};
