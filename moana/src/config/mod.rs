//! 内核镜像的编译期配置。

mod kernel;

#[doc(hidden)]
pub use kernel::__validate;
pub use kernel::{IrqchipConfig, KernelConfig};
pub use moa_cpucap::CpuCap;
