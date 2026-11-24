//! Moana 启动加载器。

#![no_std]
#![feature(const_cmp, const_trait_impl)]

mod boot;
mod config;
mod drivers;
mod head;
mod mmap;
mod smp;

pub use config::{
    CpuMapEntry, EarlyIrqchip, EarlySerial, LdrConfig, PhysRange, SharedRam, SpiRoute,
};
pub use drivers::{
    Pl011, SerialConfig, SerialDataBits, SerialInitError, SerialMmio, SerialParity, SerialStopBits,
    Uart16550, Uart16550IoWidth, Uart16550Registers,
};
#[doc(hidden)]
pub use head::__entry;
pub use mmap::{BootMappings, PhysBlocks};
pub use moa_rt_ldr_macros::runtime_ldr;
#[doc(hidden)]
pub use smp::__BootStack;
