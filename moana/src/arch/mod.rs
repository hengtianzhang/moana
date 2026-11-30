//! 内核使用的架构接口。

mod entry;
mod regs;
mod trap;

pub use entry::__entry;
pub(crate) use trap::disable_exceptions;
