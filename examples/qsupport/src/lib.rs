//! QEMU 示例显式调用的启动资源、线程配置和 IPC 辅助操作。

#![no_std]
#![feature(macro_metavar_expr_concat)]

mod machine;
mod register_ipc;
mod setup;
mod shared;
mod worker;

pub use machine::{counter, tick_rate};
pub use register_ipc::Packet;
pub use setup::{Setup, boot_info, millis};
pub use shared::shared_page;
pub use worker::{Worker, park};
