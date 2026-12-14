//! 加载器入口、内存和设备分配。

#![no_std]
#![cfg_attr(not(test), no_main)]

#[moana_ldr::runtime_ldr]
struct Board;

moana_ldr::embed_boot_packages!(env!("MOANA_KERNEL_PACKAGE"), env!("MOANA_APP_PACKAGE"));
