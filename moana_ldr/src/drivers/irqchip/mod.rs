//! Interrupt controller driver for the loader.

mod dispatch;
mod gicv2;
mod gicv3;
mod lpi_routes;

pub(crate) use dispatch::{
    irqchip_init_boot_data, irqchip_init_cpu, irqchip_init_global, irqchip_init_spi_routes,
    mmio_ranges,
};
pub(crate) use gicv3::{boot_its, boot_its_count, init_its};
pub(crate) use lpi_routes::boot_lpis;
