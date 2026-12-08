//! 加载器的中断控制器驱动。

mod dispatch;
mod gicv2;
mod gicv3;

pub(crate) use dispatch::{init_boot_data, init_cpu, init_global, init_spi_routes, mmio_ranges};
