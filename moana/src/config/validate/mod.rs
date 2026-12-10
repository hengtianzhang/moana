//! 内核配置的静态和启动期校验。

mod boot;
mod cpu;
mod irq;
mod psci;

pub use boot::__validate;
pub(crate) use boot::check_kernel_config;
