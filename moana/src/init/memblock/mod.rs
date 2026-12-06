//! 启动期物理内存登记和分配。

mod alloc;
mod error;
mod region;

pub use alloc::Memblock;

pub use error::{MemBlockError, Result};
pub use region::MemBlockType;
