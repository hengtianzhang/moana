//! Moana 的 `AArch64` 多内核单核心微内核。每个实例管理一个处理器核心。
//!
//! 通过 [`runtime`] 绑定实现了 [`config::KernelConfig`] 的板型配置。

#![no_std]
#![feature(adt_const_params)]
#![feature(integer_widen_truncate)]
#![feature(const_trait_impl)]

extern crate moa_mem as _;

mod arch;
mod init;
mod kernel;
mod object;
mod syscall;

pub mod config;

#[doc(hidden)]
pub use arch::{__entry, __halt, __resume};
pub use moa_rt_macros::runtime;
