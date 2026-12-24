//! The Moana user-space runtime provides [`cap`] for capability operations, [`ipc`] for messaging
//! and [`fault`] for receiving faults.
//!
//! System calls run on `aarch64-unknown-none` and panic on other targets.
//! Callers must preserve the invariants of live Rust allocations, references, and thread contexts.
//!
//! Define the program entry point with [`main`]. The runtime sets up TLS for the first thread.
//! Constructors and the entry point can read boot arguments via [`boot::bootarg`].
//! See [`exit`] for normal returns and [`panic`](macro@panic) for the panic callback.
//! For other threads, the creator prepares TLS with [`tls::TlsImage`] and sets PC, SP, and TP
//! before starting the thread.
//! [`section`] exposes the ELF section boundaries of the user image.

#![no_std]
#![feature(integer_widen_truncate)]
#![feature(linkage, macro_metavar_expr_concat, thread_local)]

extern crate moa_mem as _;

mod panic;
mod rt;
mod sys;

pub mod boot;
pub mod cap;
pub mod fault;
pub mod ipc;
pub mod moa;
pub mod sched;
pub mod section;
pub mod tls;

pub use moa_rt_std_macros::{exit, main, panic};
#[doc(hidden)]
pub use rt::{__prepare_tls, __start, __tls_base};
pub use rt::{ExitCode, Termination};
