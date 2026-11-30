//! 内核镜像的编译期配置。

mod kernel;

pub use kernel::{IrqchipConfig, KernelConfig};
pub use moa_cpucap::CpuCap;
