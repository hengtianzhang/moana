//! 内核启动。

mod boot;
mod memblock;
mod memory;
mod paging;
mod root;

pub(crate) use boot::start_kernel;
