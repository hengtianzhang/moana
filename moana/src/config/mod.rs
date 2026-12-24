//! Per-core validation during kernel configuration and boot.

mod kernel;
mod validate;

pub use kernel::{KernelConfig, SuspendConfig, SuspendState};
pub use moa_boot::{BootConfig, GicV2Config, GicV3Config, IrqchipConfig, PsciConduit};
pub use moa_cpucap::CpuCap;
pub use moa_time::Tick;
pub use moa_uapi::{PhysAddr, PhysRange};
#[doc(hidden)]
pub use validate::__validate;
pub(crate) use validate::check_kernel_config;
