//! QEMU virt 根任务的串口运行时。
//!
//! 使用本库的根任务在入口前执行构造函数。各核从启动信息读取逻辑核号和核数，
//! 共同使用一页控制区和每核 16 KiB 的记录环。CPU0 运行唯一的串口服务线程。
//! 各核根任务正常返回时，析构函数刷完输出，由 CPU0 关闭 QEMU。
//! 调用 [`skip_auto_shutdown`] 后，析构返回并继续执行各核的退出回调。
//!
//! 启动配置须向每核授予同一块从零开始的共享 RAM，长度为 4 KiB 加每核 16 KiB。
//! 只向 CPU0 授予 PL011 MMIO 页及其 SPI 33，并为运行时保留 SGI 15。
//! 根任务须为共享映射预留从 1 GiB 起的虚拟地址窗口，并保留窗口前的 UART 页和服务栈。
//! 构造函数占用的初始能力槽可通过 [`first_free_slot`] 跳过。

#![no_std]
#![feature(const_trait_impl, integer_widen_truncate)]

mod console;
mod macros;
mod ring;
mod server;
mod setup;
mod uart;

#[doc(hidden)]
pub use console::__write;
pub use console::{cpuid, dropped, first_free_slot, flush, print_in_cpu_order, skip_auto_shutdown};
