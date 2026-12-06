//! Moana 内核。
//!
//! Moana 是使用 Rust 编写、面向嵌入式场景的多内核微内核，
//! 每个内核实例管理单个处理器核心，仅支持 `AArch64`。
//! 当前处于骨架搭建阶段。

#![no_std]
#![feature(integer_widen_truncate)]
#![feature(const_trait_impl)]

mod arch;
mod halt;
mod init;
mod kernel;
mod mmap;
mod syscall;

pub mod config;
pub mod memblock;

#[doc(hidden)]
pub use arch::__entry;
#[doc(hidden)]
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
pub use arch::__resume;
#[doc(hidden)]
pub use halt::halt as __halt;
pub use moa_rt_macros::runtime;
