// SPDX-License-Identifier: Apache-2.0
//! 中断控制器接口与板级 SPI 路由。

use super::cpu::CpuMap;
use super::loader::LoaderConfig;

pub(crate) const FIRST_SPI: usize = 32;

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
    /// GIC 的硬件 SPI INTID，从 32 开始。
    pub intid: u16,
    /// 目标核心，编码与 [`CpuMapEntry::mpidr_affinity`](super::CpuMapEntry::mpidr_affinity) 相同。
    pub target_mpidr_affinity: u64,
    /// GIC 输入的触发方式。
    pub trigger: IrqTrigger,
}

/// 由加载器二进制程序提供的中断控制器初始化接口。
pub trait EarlyIrqchip: Sync {
    /// 启动核执行一次，初始化 Distributor，保持各条 SPI 禁用。
    ///
    /// # Safety
    /// 设备寄存器须已有有效的 Device 映射，调用期间须独占控制器并屏蔽本地 IRQ。
    unsafe fn init_global(&self);

    /// 每个核在本核初始化中断接口。GICv2 在此读取并记录本核的硬件目标掩码。
    ///
    /// # Safety
    /// 全局初始化须已完成并对本核可见，调用时本地 IRQ 须屏蔽。
    /// `mpidr_affinity` 须是当前核的 affinity。
    unsafe fn init_cpu(&self, mpidr_affinity: u64);

    /// 启动核配置 SPI 的目标与触发方式，各条 SPI 保持禁用。
    /// 对需要登记硬件目标的控制器，目标核须先完成本地初始化。
    ///
    /// # Safety
    /// 全局初始化须已完成，已登记的本地初始化结果须对启动核可见。
    /// 调用期间须独占 Distributor，设备映射须保持有效。
    unsafe fn init_spi_routes(&self, routes: &[SpiRoute]);
}

/// 按配置顺序返回分配给指定 affinity 的 SPI INTID。
pub(crate) fn spi_intids<C: LoaderConfig>(affinity: u64) -> impl Iterator<Item = u16> {
    C::SPI_ROUTES
        .iter()
        .filter(move |route| route.target_mpidr_affinity == affinity)
        .map(|route| route.intid)
}

/// 检查 SPI INTID 的下限、唯一性和目标核归属。
pub(super) const fn validate<C: LoaderConfig>() {
    let cpus = CpuMap::new::<C>();
    let mut routes = C::SPI_ROUTES;
    while let Some((route, remaining)) = routes.split_first() {
        assert!(route.intid as usize >= FIRST_SPI, "SPI_ROUTES contains an SGI or PPI INTID");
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
