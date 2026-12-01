//! 内核配置及启动时的逐核校验。

mod cpucap;
mod kernel;
mod psci;
mod tick;

#[doc(hidden)]
pub use kernel::__validate;
pub(crate) use kernel::check_kernel_config;
pub use kernel::{IrqchipConfig, KernelConfig};
pub use moa_cpucap::CpuCap;
