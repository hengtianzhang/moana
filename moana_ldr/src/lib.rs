//! Moana 启动加载器。
//!
//! 按板型配置初始化启动环境，为各核装载内核与根任务。
//! 使用 [`runtime_ldr`] 绑定 [`config::LoaderConfig`]。

#![no_std]
#![allow(internal_features)]
#![feature(allow_internal_unstable)]
#![feature(const_trait_impl)]

extern crate moa_mem as _;

#[macro_use]
mod print;

mod arch;
mod boot;
mod cpus;
mod drivers;
mod mmap;
mod packages;
mod panic;
mod stack;
mod tick;

pub mod config;
pub mod moa;
pub mod sync;

#[doc(hidden)]
pub use arch::__entry;
pub use moa_rt_ldr_macros::runtime_ldr;
#[doc(hidden)]
pub use panic::__panic;
#[doc(hidden)]
pub use print::{__print, __print_for};
#[doc(hidden)]
pub use stack::__BootStack;
