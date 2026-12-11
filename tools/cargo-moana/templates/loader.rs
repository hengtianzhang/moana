//! 加载器入口，内存和设备分配位于 `loader/board.rs`。

#![no_std]
#![cfg_attr(not(test), no_main)]

#[moana_ldr::runtime_ldr]
struct Board;

include!(concat!(env!("OUT_DIR"), "/board.rs"));

moana_ldr::embed_boot_packages!(env!("MOANA_KERNEL_PACKAGE"), env!("MOANA_APP_PACKAGE"));
