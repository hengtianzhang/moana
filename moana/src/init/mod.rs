//! 内核启动。

mod boot;
mod memory;

pub(crate) use boot::start_kernel;
