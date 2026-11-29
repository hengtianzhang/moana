//! 按板型配置初始化中断控制器。

use super::gicv3::GicV3;
use super::{gicv2, gicv3};
use crate::config::{GicConfig, LoaderConfig};

/// 初始化分发器，保持 SPI 禁用。
///
/// # Safety
/// 主核须已初始化串口和设备映射，并在本核 IRQ 屏蔽时独占调用一次。
pub(crate) unsafe fn init_global<C: LoaderConfig>() {
    // SAFETY: 调用方保证设备映射及独占访问。
    unsafe {
        match C::IRQCHIP {
            GicConfig::V2 { distributor, cpu_interface } => {
                gicv2::GIC.init_global(distributor, cpu_interface);
            },
            GicConfig::V3 { distributor, redistributors, .. } => {
                gicv3::GIC.init_global::<C>(distributor, redistributors);
            },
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
            GicConfig::V2 { .. } => gicv2::GIC.init_cpu(mpidr_affinity),
            GicConfig::V3 { redistributors, redistributor_stride, .. } => {
                GicV3::init_cpu::<C>(mpidr_affinity, redistributors, redistributor_stride);
            },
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
            GicConfig::V2 { .. } => gicv2::GIC.init_spi_routes(C::SPI_ROUTES),
            GicConfig::V3 { .. } => gicv3::GIC.init_spi_routes::<C>(),
        }
    }
}
