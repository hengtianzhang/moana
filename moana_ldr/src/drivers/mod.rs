//! 加载器使用的设备驱动。

mod irqchip;
mod serial;

pub use irqchip::{GicV2, GicV3};
pub use serial::{
    Pl011, SerialBaudrate, SerialConfig, SerialDataBits, SerialParity, SerialStopBits, Uart16550,
    Uart16550IoWidth, Uart16550Registers,
};
