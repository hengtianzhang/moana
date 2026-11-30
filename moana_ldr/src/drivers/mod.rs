//! 加载器使用的设备驱动。

mod dispatch;

pub mod irqchip;
pub mod serial;

pub(crate) use dispatch::devices_ranges;
