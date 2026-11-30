//! 按板型配置初始化中断控制器。

use moa_boot::PhysRange;

use super::{gicv2, gicv3};
use crate::config::{IrqchipConfig, LoaderConfig};

/// 返回分发器区间，以及 `GICv2` 的 CPU 接口区间或 `GICv3` 的所有重分发器区间。
pub(crate) const fn mmio_ranges<C: LoaderConfig>() -> (PhysRange, &'static [PhysRange]) {
    const {
        match C::IRQCHIP {
            IrqchipConfig::GicV2(config) => {
                let [distributor, cpu_interface] = config.mmio_ranges();
                (distributor, &[cpu_interface])
            },
            IrqchipConfig::GicV3(config) => config.mmio_ranges(),
        }
    }
}

/// 初始化分发器，保持 SPI 禁用。
///
/// # Safety
/// 主核须已初始化串口和设备映射，并在本核 IRQ 屏蔽时独占调用一次。
pub(crate) unsafe fn init_global<C: LoaderConfig>() {
    // SAFETY: 调用方保证设备映射及独占访问。
    unsafe {
        match C::IRQCHIP {
            IrqchipConfig::GicV2(config) => gicv2::GIC.init_global(config),
            IrqchipConfig::GicV3(config) => gicv3::GIC.init_global::<C>(&config),
        }
    }
}

/// 初始化本核的中断接口。
///
/// # Safety
/// 全局初始化须已发布，调用时须屏蔽本核 IRQ，参数须为本核 affinity。
pub(crate) unsafe fn init_cpu<C: LoaderConfig>(mpidr_affinity: u64) {
    // SAFETY: 调用方保证全局配置可见且当前核独占本核中断接口。
    unsafe {
        match C::IRQCHIP {
            IrqchipConfig::GicV2(_) => gicv2::GIC.init_cpu(mpidr_affinity),
            IrqchipConfig::GicV3(config) => config.init_cpu::<C>(mpidr_affinity),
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
            IrqchipConfig::GicV2(_) => gicv2::GIC.init_spi_routes(C::SPI_ROUTES),
            IrqchipConfig::GicV3(_) => gicv3::GIC.init_spi_routes::<C>(),
        }
    }
}
