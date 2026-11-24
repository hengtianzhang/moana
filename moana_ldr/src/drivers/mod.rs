//! 加载器使用的设备驱动。

mod serial;

pub use serial::{
    Pl011, SerialConfig, SerialDataBits, SerialInitError, SerialMmio, SerialParity, SerialStopBits,
    Uart16550, Uart16550IoWidth, Uart16550Registers,
};
