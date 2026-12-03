//! 内核配置及启动时的逐核校验。

mod cpucap;
mod kernel;
mod psci;

pub(crate) use cpucap::user_hwcap;
#[doc(hidden)]
pub use kernel::__validate;
pub(crate) use kernel::check_kernel_config;
pub use kernel::{IrqchipConfig, KernelConfig, SuspendState};
pub use moa_boot::{BootConfig, PsciConduit};
pub use moa_cpucap::CpuCap;
pub use moa_uapi::{PhysAddr, PhysRange};
