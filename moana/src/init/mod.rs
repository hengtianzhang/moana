//! 内核启动。

mod boot;
mod memblock;
mod paging;
mod root;
mod state;

pub(crate) use boot::start_kernel;
