// SPDX-License-Identifier: Apache-2.0
//! 中断控制器配置与板级 SPI 路由。

use super::cpu::CpuMap;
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

/// 单个共享外设中断（SPI）的静态路由。
#[derive(Clone, Copy, Debug)]
pub struct SpiRoute {
    /// GIC 的常规 SPI INTID，范围为 32 至 1019。
    pub intid: u16,
    /// 目标核心，编码与 [`CpuMapEntry::mpidr_affinity`](super::CpuMapEntry::mpidr_affinity) 相同。
    pub target_mpidr_affinity: u64,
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

/// 按配置顺序返回分配给指定 affinity 的 SPI INTID。
pub(crate) fn spi_intids<C: LoaderConfig>(affinity: u64) -> impl Iterator<Item = u16> {
    C::SPI_ROUTES
        .iter()
        .filter(move |route| route.target_mpidr_affinity == affinity)
        .map(|route| route.intid)
}

/// 校验中断控制器配置及 SPI 路由的 INTID 和目标核。
pub(super) const fn validate<C: LoaderConfig>() {
    match C::IRQCHIP {
        IrqchipConfig::GicV2(_) => {
            assert!(C::CPU_MAP.len() <= GicV2Config::MAX_CPUS, "GICv2 supports at most 8 CPUs");
        },
        IrqchipConfig::GicV3(_) => {
            assert!(C::CPU_CAP.has_gicv3, "GICv3 requires CPU_CAP.has_gicv3");
        },
    }

    let cpus = CpuMap::new::<C>();
    let mut routes = C::SPI_ROUTES;
    while let Some((route, remaining)) = routes.split_first() {
        let intid = route.intid as usize;
        assert!(intid >= FIRST_SPI && intid < MAX_GIC_IRQS, "SPI_ROUTES INTID must be 32..=1019");
        assert!(
            cpus.cpuid(route.target_mpidr_affinity).is_some(),
            "SPI_ROUTES targets an affinity missing from CPU_MAP"
        );
        let mut others = remaining;
        while let Some((other, rest)) = others.split_first() {
            assert!(route.intid != other.intid, "duplicate INTID in SPI_ROUTES");
            others = rest;
        }
        routes = remaining;
    }
}
