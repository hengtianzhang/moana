//! 内核启动。

mod boot;
mod memory;
mod root;

pub(crate) use boot::start_kernel;
