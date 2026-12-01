//! 内核使用的架构接口。

mod debug;
mod entry;
mod frame;
mod handlers;
mod mmu;
mod regs;
mod trap;

pub use entry::__entry;
pub(crate) use frame::TrapFrame;
pub(crate) use mmu::install_ttbr1;
pub(crate) use regs::{Ctr, Isar0, Pfr0, asid_bits};
pub(crate) use trap::disable_exceptions;
