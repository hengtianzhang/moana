//! Moana 启动加载器。

#![no_std]

mod config;

pub use config::{
    CpuMapEntry, EarlyIrqchip, EarlySerial, LdrConfig, PhysRange, SharedRam, SpiRoute,
};
