//! QEMU 示例显式调用的启动资源、线程配置和 IPC 辅助操作。

#![no_std]
#![feature(const_trait_impl)]
#![feature(macro_metavar_expr_concat)]

mod exit_lifecycle;
mod machine;
mod pci;
mod pl031;
mod register_ipc;
mod setup;
mod shared;
mod suspend;
mod worker;

pub use machine::{counter, tick_rate};
pub use pci::{PciFunction, PciRoot, bind_lpi};
pub use pl031::Pl031;
pub use register_ipc::Packet;
pub use setup::{Setup, boot_info, millis};
pub use shared::shared_page;
pub use suspend::suspend_with_rtc;
pub use worker::{Worker, park};
