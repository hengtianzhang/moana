//! Moana 启动加载器。

#![no_std]
#![allow(internal_features)]
#![feature(allow_internal_unstable)]
#![feature(const_heap)]
#![feature(const_trait_impl)]
#![feature(core_intrinsics)]

#[macro_use]
mod print;

mod arch;
mod boot;
mod cpus;
mod mmap;
mod packages;
mod panic;
mod stack;
mod tick;

pub mod config;
pub mod drivers;
pub mod sync;

#[doc(hidden)]
pub use arch::__entry;
pub use moa_align as align;
pub use moa_barrier as barrier;
pub use moa_bitflags as bitflags;
pub use moa_cpio as cpio;
pub use moa_elf as elf;
pub use moa_mmio as mmio;
pub use moa_rt_ldr_macros::runtime_ldr;
pub use moa_sizes as sizes;
pub use moa_types as types;
#[doc(hidden)]
pub use panic::__panic;
#[doc(hidden)]
pub use print::{__print, __print_for};
#[doc(hidden)]
pub use stack::__BootStack;
