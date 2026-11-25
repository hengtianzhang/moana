//! 加载器的多核启动资源。

mod bringup;
mod cputype;
mod mapping;
mod psci;
mod stack;

pub(crate) use bringup::{bringup, publish_secondary_online};
pub(crate) use cputype::CpuType;
pub use mapping::{CpuMap, cpus_init_cpu, this_affinity};
pub use stack::__BootStack;
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
pub(crate) use stack::__MOANA_LDR_BOOT_STACKS;
