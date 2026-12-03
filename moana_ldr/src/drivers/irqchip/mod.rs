//! 加载器的中断控制器驱动。

mod dispatch;
mod gic_common;
mod gicv2;
mod gicv3;

pub(crate) use dispatch::{init_boot_data, init_cpu, init_global, init_spi_routes, mmio_ranges};
pub(crate) use gic_common::{FIRST_SPI, MAX_GIC_IRQS};
pub use gicv2::GicV2Config;
pub use gicv3::GicV3Config;
