//! 内核使用的架构接口。

mod regs;
mod trap;

pub(crate) use trap::disable_exceptions;
