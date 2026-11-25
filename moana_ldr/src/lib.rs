//! Moana 启动加载器。

#![no_std]
#![allow(internal_features)]
#![feature(allow_internal_unstable)]
#![feature(const_cmp, const_trait_impl)]

#[macro_use]
mod print;
mod panic;

mod boot;
mod config;
mod cpus;
mod drivers;
mod head;
mod mmap;
mod sync;

pub use config::{
    CpuMapEntry, EarlyIrqchip, EarlySerial, LdrConfig, PhysRange, SharedRam, SpiRoute,
};
#[doc(hidden)]
pub use cpus::__BootStack;
pub use cpus::{CpuMap, cpus_init_cpu, this_affinity};
pub use drivers::{
    GicV2, GicV3, Pl011, SerialBaudrate, SerialConfig, SerialDataBits, SerialParity,
    SerialStopBits, Uart16550, Uart16550IoWidth, Uart16550Registers,
};
#[doc(hidden)]
pub use head::__entry;
pub use mmap::{BootMappings, PhysBlocks, phys_to_device_virt};
pub use moa_rt_ldr_macros::runtime_ldr;
#[doc(hidden)]
pub use panic::__panic;
#[doc(hidden)]
pub use print::{__print, __print_for};
pub use sync::{Spinlock, SpinlockGuard};
