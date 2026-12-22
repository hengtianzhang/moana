//! 加载器的编译期配置。

mod cpu;
mod irqchip;
mod loader;
mod memory;
mod serial;

pub(crate) use cpu::CpuMap;
pub use cpu::CpuMapEntry;
pub(crate) use irqchip::spi_routes;
pub use irqchip::{IrqTrigger, SpiConfig};
#[doc(hidden)]
pub use loader::__validate;
pub use loader::LoaderConfig;
pub use memory::BootResourceRam;
pub(crate) use memory::LoaderLayout;
pub use moa_boot::{BootConfig, GicV2Config, GicV3Config, IrqchipConfig, PsciConduit};
pub use moa_cpucap::CpuCap;
pub use moa_uapi::{PhysAddr, PhysRange};
pub use serial::SerialConfig;

pub use crate::drivers::{
    Pl011Config, SerialBaudrate, SerialDataBits, SerialLineConfig, SerialParity, SerialStopBits,
    Uart16550Config, Uart16550IoWidth, Uart16550Registers,
};
