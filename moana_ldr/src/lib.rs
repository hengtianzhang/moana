//! Moana 启动加载器。

#![no_std]
#![feature(const_cmp, const_trait_impl)]

mod boot;
mod config;
mod drivers;
mod head;
mod mmap;
mod panic;
mod print;
mod smp;
mod sync;

pub use config::{
    CpuMapEntry, EarlyIrqchip, EarlySerial, LdrConfig, PhysRange, SharedRam, SpiRoute,
};
pub use drivers::{
    Pl011, SerialBaudrate, SerialConfig, SerialDataBits, SerialParity, SerialStopBits, Uart16550,
    Uart16550IoWidth, Uart16550Registers,
};
#[doc(hidden)]
pub use head::__entry;
pub use mmap::{BootMappings, PhysBlocks, phys_to_device_virt};
pub use moa_rt_ldr_macros::runtime_ldr;
#[doc(hidden)]
pub use panic::__panic;
#[doc(hidden)]
pub use print::{__print, __print_for};
#[doc(hidden)]
pub use smp::__BootStack;
pub use sync::{Spinlock, SpinlockGuard};
