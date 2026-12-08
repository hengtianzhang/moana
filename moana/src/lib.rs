//! Moana 内核。
//!
//! Moana 是使用 Rust 编写、面向嵌入式场景的多内核微内核，
//! 每个内核实例管理单个处理器核心，仅支持 `AArch64`。
//! 当前处于骨架搭建阶段。

#![no_std]
#![feature(adt_const_params)]
#![feature(integer_widen_truncate)]
#![feature(const_trait_impl)]

extern crate moa_mem as _;

mod arch;
mod kernel;
mod object;
mod syscall;

pub mod config;
pub mod init;

#[doc(hidden)]
pub use arch::{__entry, __halt, __resume};
pub use moa_rt_macros::runtime;
