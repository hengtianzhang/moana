//! The loader's early console MMIO serial port.

mod amba_pl011;
mod config;
mod dispatch;
mod uart16550;

pub use amba_pl011::Pl011Config;
pub use config::{SerialBaudrate, SerialDataBits, SerialLineConfig, SerialParity, SerialStopBits};
pub(crate) use dispatch::{mmio_ranges, serial_init, serial_write_bytes};
pub use uart16550::{Uart16550Config, Uart16550IoWidth, Uart16550Registers};
