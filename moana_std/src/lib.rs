//! Moana 用户态运行库，提供 [`cap`] 能力操作、[`ipc`] 消息传输和 [`fault`] 故障接收。
//!
//! 系统调用在 `aarch64-unknown-none` 上执行，在其他目标调用会 panic。
//! 调用者须维护存活的 Rust 内存、引用及线程上下文不变量。
//!
//! 用 [`main`] 定义程序入口。首线程在运行时建立 TLS，
//! 构造函数和用户入口可通过 [`boot::bootarg`] 读取启动参数。
//! 正常返回后的处理见 [`exit`]，panic 回调见 [`panic`](macro@panic)。
//! 普通线程由创建者用 [`tls::TlsImage`] 准备 TLS，再配置 PC、SP 和 TP 后启动。
//! [`section`] 提供用户镜像的 ELF 节边界。

#![no_std]
#![feature(integer_widen_truncate)]
#![feature(linkage, macro_metavar_expr_concat, never_type, thread_local)]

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
