//! QEMU 示例共用的启动资源与线程配置。

#![no_std]
#![feature(macro_metavar_expr_concat)]

mod machine;
mod register_ipc;
mod setup;
mod shared;
mod worker;

pub use machine::{counter, tick_rate};
pub use register_ipc::Packet;
pub use setup::{Setup, millis};
pub use shared::shared_page;
pub use worker::{Worker, park};
