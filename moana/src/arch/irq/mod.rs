//! 内核中断控制器接口及静态分发。

mod dispatch;
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
mod gicv2;
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
mod gicv3;
mod power;
mod sgi;

pub(crate) use dispatch::{acknowledge, end, mmio_ranges, send_ipi, send_ipi_groups};
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
pub(crate) use dispatch::{local_base, pending, set_masked, suspend};
pub(crate) use power::SpiBank;
pub(crate) use sgi::{SGI_TARGET_LIST, sgi_target};
