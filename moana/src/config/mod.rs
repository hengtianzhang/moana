//! 内核镜像的编译期配置。

mod kernel;

pub use kernel::{GicConfig, KernelConfig};
pub use moa_cpucap::CpuCap;
