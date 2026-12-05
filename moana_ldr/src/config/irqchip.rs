// SPDX-License-Identifier: Apache-2.0
//! 中断控制器配置与板级 SPI 路由。

use super::loader::LoaderConfig;
use crate::drivers::irqchip::{FIRST_SPI, GicV2Config, GicV3Config, MAX_GIC_IRQS};

/// GIC 的 SPI 输入触发方式。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IrqTrigger {
    /// 高电平有效。
    Level,
    /// 上升沿触发。
    Edge,
}

/// 分配给一个核心的共享外设中断（SPI）。
#[derive(Clone, Copy, Debug)]
pub struct SpiConfig {
    /// GIC 的常规 SPI INTID，范围为 32 至 1019。
    pub intid: u16,
    /// GIC 输入的触发方式。
    pub trigger: IrqTrigger,
}

/// 板型的中断控制器类型和寄存器布局。
/// 加载器按控制器版本映射分发器及本地中断接口的 MMIO 区间。
#[derive(Clone, Copy, Debug)]
pub enum IrqchipConfig {
    /// `GICv2` 使用 MMIO 访问分发器和 `CPU` 接口。
    GicV2(GicV2Config),
    /// `GICv3` 通过系统寄存器访问 `CPU` 接口。
    GicV3(GicV3Config),
}

/// 按 CPU 表及核内配置顺序遍历 SPI，附带目标逻辑核号。
pub(crate) fn spi_routes<C: LoaderConfig>() -> impl Iterator<Item = (usize, &'static SpiConfig)> {
    C::CPU_MAP
        .iter()
        .enumerate()
        .flat_map(|(cpuid, cpu)| cpu.spis().iter().map(move |spi| (cpuid, spi)))
}

/// 校验中断控制器配置和整个 CPU 表中的 SPI 编号。
pub(super) const fn validate<C: LoaderConfig>() {
    if let IrqchipConfig::GicV2(_) = C::IRQCHIP {
        assert!(C::CPU_MAP.len() <= GicV2Config::MAX_CPUS, "GICv2 supports at most 8 CPUs");
    }

    let mut seen = [false; MAX_GIC_IRQS];
    let mut cpus = C::CPU_MAP;
    while let Some((cpu, remaining_cpus)) = cpus.split_first() {
        let mut spis = cpu.spis();
        while let Some((spi, remaining_spis)) = spis.split_first() {
            let intid = spi.intid as usize;
            assert!(intid >= FIRST_SPI && intid < MAX_GIC_IRQS, "SPI INTID must be 32..=1019");
            assert!(!seen[intid], "duplicate SPI INTID in CPU_MAP");
            seen[intid] = true;
            spis = remaining_spis;
        }
        cpus = remaining_cpus;
    }
}
