//! Moana 启动加载器。

#![no_std]
#![allow(internal_features)]
#![feature(allow_internal_unstable)]
#![feature(const_cmp, const_trait_impl)]

#[macro_use]
mod print;

mod boot;
mod cpus;
mod head;
#[allow(unfulfilled_lint_expectations, reason = "裸机启动汇编会使用页表布局和偏移量")]
#[expect(dead_code, unused_imports, reason = "宿主构建只使用设备地址转换")]
mod mmap;
mod packages;
mod panic;
mod stack;

pub mod config;
pub mod drivers;
pub mod sync;

#[doc(hidden)]
pub use head::__entry;
pub use moa_rt_ldr_macros::runtime_ldr;
#[doc(hidden)]
pub use panic::__panic;
#[doc(hidden)]
pub use print::{__print, __print_for};
#[doc(hidden)]
pub use stack::__BootStack;
