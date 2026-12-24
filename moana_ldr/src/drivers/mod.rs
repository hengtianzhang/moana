//! Device driver used by the loader.

mod dispatch;
mod irqchip;
mod serial;

pub(crate) use dispatch::{devices_ranges, gic_and_serial_ranges};
pub(crate) use irqchip::{
    boot_its, boot_its_count, boot_lpis, init_its, irqchip_init_boot_data, irqchip_init_cpu,
    irqchip_init_global, irqchip_init_spi_routes,
};
pub use serial::{
    Pl011Config, SerialBaudrate, SerialDataBits, SerialLineConfig, SerialParity, SerialStopBits,
    Uart16550Config, Uart16550IoWidth, Uart16550Registers,
};
pub(crate) use serial::{serial_init, serial_write_bytes};
