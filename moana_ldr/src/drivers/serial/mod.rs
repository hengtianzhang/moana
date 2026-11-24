//! 加载器早期控制台的 MMIO 串口。

mod amba_pl011;
mod config;
mod uart16550;

pub use amba_pl011::Pl011;
pub use config::{SerialBaudrate, SerialConfig, SerialDataBits, SerialParity, SerialStopBits};
pub use uart16550::{Uart16550, Uart16550IoWidth, Uart16550Registers};
