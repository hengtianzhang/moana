//! 加载器的编译期配置。

mod cpu;
mod irqchip;
mod loader;
mod memory;
mod serial;

pub(crate) use cpu::CpuMap;
pub use cpu::CpuMapEntry;
pub(crate) use irqchip::spi_routes;
pub use irqchip::{IrqTrigger, IrqchipConfig, SpiConfig};
#[doc(hidden)]
pub use loader::__validate;
pub use loader::LoaderConfig;
pub(crate) use memory::LoaderLayout;
pub use moa_boot::{BootConfig, PsciConduit};
pub use moa_cpucap::CpuCap;
pub use moa_uapi::{PhysAddr, PhysRange};
pub use serial::SerialConfig;
