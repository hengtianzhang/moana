//! Moana 的 CPU 能力目录和镜像配置。

#![no_std]

mod capabilities;

pub use capabilities::{Capability, CpuCap, HwCap};
