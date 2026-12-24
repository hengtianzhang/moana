//! Static and boot-time validation of kernel configuration.

mod boot;
mod cpu;
mod irq;
mod psci;

pub use boot::__validate;
pub(crate) use boot::check_kernel_config;
