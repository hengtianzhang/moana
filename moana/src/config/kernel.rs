//! 内核镜像的配置及其静态和逐核校验。

use core::iter;

use moa_boot::{
    BootConfig, BootInfo, KernelBootStatus, validate_boot_config, validate_counter_frequency,
};
use moa_sizes::Sizes;
use moa_uapi::{PhysAddr, PhysRange};

use super::{cpucap, psci};
use crate::halt;

/// 板型的中断控制器类型和寄存器布局。
/// 内核根据控制器版本和寄存器布局确定需要以 `Device` 属性映射的物理区间。
#[derive(Clone, Copy, Debug)]
pub enum IrqchipConfig {
    /// `GICv2` 使用 MMIO 访问分发器和 `CPU` 接口。
    GicV2 {
        /// 分发器实现的常规 INTID 数量，包括 SGI、PPI 和 SPI。
        irq_count: u32,
        /// `GICD` 的物理基址。
        distributor: PhysAddr,
        /// `GICC` 的物理基址。
        cpu_interface: PhysAddr,
    },
    /// `GICv3` 通过系统寄存器访问 `CPU` 接口。
    GicV3 {
        /// 分发器实现的常规 INTID 数量，包括 SGI、PPI 和 SPI。
        irq_count: u32,
        /// `GICD` 的物理基址。
        distributor: PhysAddr,
        /// `GICR` 的物理区间，可包含多个不连续区间。查找本核重分发器时按区间遍历。
        redistributors: &'static [PhysRange],
    },
}

impl IrqchipConfig {
    pub(crate) const fn irq_count(self) -> u32 {
        match self {
            Self::GicV2 { irq_count, .. } | Self::GicV3 { irq_count, .. } => irq_count,
        }
    }

    pub(crate) fn mmio_ranges(self) -> impl Iterator<Item = PhysRange> {
        let (dist, cpu, redistributors) = match self {
            Self::GicV2 { distributor, cpu_interface, .. } => (
                PhysRange::from(distributor, u64::SZ_4K),
                Some(PhysRange::from(cpu_interface, u64::SZ_8K)),
                [].as_slice(),
            ),
            Self::GicV3 { distributor, redistributors, .. } => {
                (PhysRange::from(distributor, u64::SZ_64K), None, redistributors)
            },
        };
        iter::once(dist).chain(cpu).chain(redistributors.iter().copied())
    }
}

/// 由板型固件描述的 PSCI 空闲状态。退出时延使用系统计数器 tick。
#[derive(Clone, Copy, Debug)]
pub struct SuspendState {
    /// 固件接受的 `CPU_SUSPEND` 的 `power_state` 编码。
    pub parameter: u32,
    /// 从唤醒事件到内核可继续执行的最坏时延。
    pub exit_ticks: u64,
    /// 此状态下本核虚拟定时器能否触发唤醒。
    pub timer_wakes: bool,
    /// 入睡时须由内核静止本核 GIC 接口，唤醒后恢复。
    pub quiesce_gic: bool,
    /// 平台将丢失共享分发器状态，由进入深睡的核负责恢复。
    pub save_distributor: bool,
}

/// 一份内核镜像的编译期配置。
///
/// 内核二进制程序按核心组实现此 trait，通用配置来自 `moatargets` 的构建计划。
/// 固件睡眠状态由板型按其支持的深度提供。
pub trait KernelConfig: BootConfig {
    /// 本核的 standby 参数，由板型按实际唤醒能力选择。
    const LIGHT_SLEEP: Option<SuspendState> = None;

    /// 最后一个在线核使用的 powerdown 参数，要求保留内核及用户 RAM。
    const DEEP_SLEEP: Option<SuspendState> = None;

    /// `EL1` 虚拟定时器（`CNTV`）的 `GIC` PPI INTID，范围为 16 至 31。
    /// 由内核二进制程序按板型填写。
    const TIMER_INTID: u16;

    /// 由内核二进制程序按板型填写的中断控制器类型和寄存器布局。
    /// 选择 `GICv3` 时须启用 `CPU_CAP.has_gicv3`。
    const IRQCHIP: IrqchipConfig;
}

/// 由 `#[moana::runtime]` 在绑定板型时校验内核静态配置。
#[doc(hidden)]
pub const fn __validate<C: KernelConfig>() {
    if let Some(state) = C::LIGHT_SLEEP {
        assert!(!state.quiesce_gic && !state.save_distributor);
    }
    validate_boot_config::<C>(matches!(C::IRQCHIP, IrqchipConfig::GicV3 { .. }));
    assert!(matches!(C::TIMER_INTID, 16..=31), "TIMER_INTID must be a GIC PPI (16..=31)");
    let count = C::IRQCHIP.irq_count();
    assert!(
        matches!(count, 32..=992) && count.is_multiple_of(32) || count == 1020,
        "invalid GIC INTID count"
    );
}

/// 核对本核的硬件和固件配置，向加载器报告首个错误并停机。
#[moa_sec_macros::init]
pub(crate) fn check_kernel_config<C: KernelConfig>(bootinfo: &BootInfo) {
    let status = if validate_counter_frequency::<C>().is_err() {
        KernelBootStatus::COUNTER_FREQUENCY_MISMATCH
    } else if let Err(status) = psci::check::<C>() {
        status
    } else if !cpucap::check::<C>() {
        KernelBootStatus::CPU_CAP_MISMATCH
    } else {
        return;
    };
    bootinfo.report_kernel_status(status);
    halt::halt();
}
