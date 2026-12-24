//! Moana is an `AArch64` microkernel. Each kernel instance manages one processor core.
//!
//! Board-specific configuration of [`config::KernelConfig`] is implemented via [`runtime`].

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
