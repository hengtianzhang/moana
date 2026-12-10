// SPDX-License-Identifier: Apache-2.0
//! 本核启动时校验的中断配置。

use moa_boot::{
    BootInfo, FIRST_SPI, GicV2Config, IrqchipConfig, KernelBootStatus, MAX_GIC_IRQS, Result,
};

use crate::config::KernelConfig;

#[inline(always)]
pub(super) fn check<C: KernelConfig>(bootinfo: &BootInfo, spis: &[u16]) -> Result<()> {
    let count = bootinfo.irq_count as usize;
    let valid_count = (FIRST_SPI..MAX_GIC_IRQS as usize).contains(&count)
        && count.is_multiple_of(32)
        || count == MAX_GIC_IRQS as usize;
    let valid = valid_count
        && spis.iter().all(|&spi| (FIRST_SPI..count).contains(&usize::from(spi)))
        && match C::IRQCHIP {
            IrqchipConfig::GicV2(_) => {
                bootinfo.cpus.count as usize <= GicV2Config::MAX_CPUS
                    && bootinfo.irqchip_data.count == bootinfo.cpus.count
            },
            IrqchipConfig::GicV3(_) => bootinfo.irqchip_data.count == 0,
        };
    valid.then_some(()).ok_or(KernelBootStatus::INVALID_IRQ_CONFIG)
}
