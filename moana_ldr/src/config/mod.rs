//! 加载器的编译期配置。

mod cpu;
mod irqchip;
mod loader;
mod memory;
mod serial;

pub(crate) use cpu::CpuMap;
pub use cpu::CpuMapEntry;
pub(crate) use irqchip::{FIRST_SPI, spi_intids};
pub use irqchip::{IrqTrigger, IrqchipConfig, SpiRoute};
#[doc(hidden)]
pub use loader::__validate;
pub use loader::LoaderConfig;
pub(crate) use memory::LoaderLayout;
pub use moa_cpucap::CpuCap;
pub use serial::EarlySerialConfig;
