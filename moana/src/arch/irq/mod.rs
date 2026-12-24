//! Kernel interrupt controller interface and static dispatch.

mod common;
mod dispatch;
mod gicv2;
mod gicv3;
mod init;
mod its;
mod power;

pub(crate) use dispatch::{
    irqchip_acknowledge, irqchip_encode_ipi, irqchip_end, irqchip_handoff, irqchip_mask,
    irqchip_pending, irqchip_send_ipi, irqchip_unmask,
};
pub(crate) use gicv3::SgiTarget;
pub(crate) use init::{irqchip_init_ipi, irqchip_mmio_ranges};
pub(crate) use its::ItsState;
pub(crate) use power::{irqchip_init_spi_snapshot, irqchip_spi_snapshot_layout, irqchip_suspend};
