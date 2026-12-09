//! 内核中断控制器接口及静态分发。

mod common;
mod dispatch;
mod gicv2;
mod gicv3;
mod power;

pub(crate) use dispatch::{
    irqchip_acknowledge, irqchip_encode_ipi, irqchip_end, irqchip_init_ipi, irqchip_mmio_ranges,
    irqchip_pending, irqchip_send_ipi, irqchip_set_masked, irqchip_spi_snapshot_layout,
    irqchip_suspend,
};
