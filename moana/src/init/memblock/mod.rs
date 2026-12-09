//! 启动期物理内存登记和分配。

mod alloc;
mod error;
mod region;

pub(super) use alloc::Memblock;

pub(super) use error::{MemBlockError, Result};
pub(super) use region::MemBlockType;
