//! 按板型配置初始化中断控制器。

use moa_boot::MmioRanges;
use moa_uapi::{PhysAddr, PhysRange};

use super::gicv2::{self, GicV2};
use super::gicv3::{self, GicV3};
use crate::config::{IrqchipConfig, LoaderConfig};

/// 加载器按全局初始化、各核初始化、SPI 路由的顺序调用中断控制器驱动。
pub(super) trait Irqchip: const MmioRanges<Self::Config> {
    /// 此驱动使用的板级寄存器配置。
    type Config;

    /// 初始化共享分发器，保持 SPI 禁用。
    ///
    /// # Safety
    /// 主核须在设备映射和串口就绪后、屏蔽本核 IRQ 时独占调用一次。
    /// 配置须与硬件一致，固件须允许访问相应寄存器。
    unsafe fn init_global<C: LoaderConfig>(&self, config: &Self::Config) -> u32;

    /// 初始化当前核的中断接口。
    ///
    /// # Safety
    /// 全局初始化须已发布，当前核须屏蔽 IRQ 并独占本地接口。
    /// 配置须与全局初始化一致，`mpidr_affinity` 须属于当前核。
    unsafe fn init_cpu<C: LoaderConfig>(
        &self,
        config: &Self::Config,
        mpidr_affinity: u64,
    ) -> PhysAddr;

    /// 设置板级 SPI 的目标核和触发方式，保持中断禁用。
    ///
    /// # Safety
    /// 调用核须已观察到各核的初始化结果，独占分发器和驱动启动数据。
    unsafe fn init_spi_routes<C: LoaderConfig>(&self);

    /// 返回当前核应交给内核的中断控制器私有数据。
    fn init_boot_data<C: LoaderConfig>(&self) -> &[u8] {
        &[]
    }
}

/// 返回分发器和全部本地接口的物理区间。
pub(crate) const fn mmio_ranges<C: LoaderConfig>() -> &'static [PhysRange] {
    const {
        match &C::IRQCHIP {
            IrqchipConfig::GicV2(config) => GicV2::mmio_ranges(config),
            IrqchipConfig::GicV3(config) => GicV3::mmio_ranges(config),
        }
    }
}

/// 初始化分发器，保持 SPI 禁用并返回实现的 INTID 数量。
///
/// # Safety
/// 主核须已初始化串口和设备映射，并在本核 IRQ 屏蔽时独占调用一次。
pub(crate) unsafe fn init_global<C: LoaderConfig>() -> u32 {
    // SAFETY: 调用方保证设备映射及独占访问。
    unsafe {
        match &C::IRQCHIP {
            IrqchipConfig::GicV2(config) => gicv2::GIC.init_global::<C>(config),
            IrqchipConfig::GicV3(config) => gicv3::GIC.init_global::<C>(config),
        }
    }
}

/// 初始化本核中断接口，返回重分发器物理基址。`GICv2` 返回零。
///
/// # Safety
/// 全局初始化须已发布，调用时须屏蔽本核 IRQ，参数须为本核 affinity。
pub(crate) unsafe fn init_cpu<C: LoaderConfig>(mpidr_affinity: u64) -> PhysAddr {
    // SAFETY: 调用方保证全局配置可见且当前核独占本核中断接口。
    unsafe {
        match &C::IRQCHIP {
            IrqchipConfig::GicV2(config) => gicv2::GIC.init_cpu::<C>(config, mpidr_affinity),
            IrqchipConfig::GicV3(config) => gicv3::GIC.init_cpu::<C>(config, mpidr_affinity),
        }
    }
}

/// 写入板型指定的 SPI 目标和触发方式。
///
/// # Safety
/// 所有目标核的本地初始化须已发布，调用期间须独占分发器。
pub(crate) unsafe fn init_spi_routes<C: LoaderConfig>() {
    // SAFETY: 调用方保证设备映射有效及本地初始化已发布。
    unsafe {
        match C::IRQCHIP {
            IrqchipConfig::GicV2(_) => gicv2::GIC.init_spi_routes::<C>(),
            IrqchipConfig::GicV3(_) => gicv3::GIC.init_spi_routes::<C>(),
        }
    }
}

/// 返回中断控制器的启动数据。
pub(crate) fn init_boot_data<C: LoaderConfig>() -> &'static [u8] {
    match C::IRQCHIP {
        IrqchipConfig::GicV2(_) => gicv2::GIC.init_boot_data::<C>(),
        IrqchipConfig::GicV3(_) => gicv3::GIC.init_boot_data::<C>(),
    }
}
