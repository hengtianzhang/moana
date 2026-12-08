//! 加载器的中断控制器驱动。

mod dispatch;
mod gicv2;
mod gicv3;

pub(crate) use dispatch::{
    irqchip_init_boot_data, irqchip_init_cpu, irqchip_init_global, irqchip_init_spi_routes,
    mmio_ranges,
};
