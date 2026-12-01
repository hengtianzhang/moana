//! 内核镜像的配置及其静态和逐核校验。

use moa_boot::{BootInfo, KernelBootStatus, PhysRange, PsciConduit};
use moa_cpucap::{CpuCap, valid_cache_step};
use moa_sizes::Sizes;
use moa_uapi::PhysAddr;

use super::{cpucap, psci, tick};
use crate::halt;

/// 板型的中断控制器类型和寄存器布局。
/// 内核根据控制器版本和寄存器布局确定需要以 `Device` 属性映射的物理区间。
#[derive(Clone, Copy, Debug)]
pub enum IrqchipConfig {
    /// `GICv2` 使用 MMIO 访问分发器和 `CPU` 接口。
    GicV2 {
        /// `GICD` 的物理基址。
        distributor: PhysAddr,
        /// `GICC` 的物理基址。
        cpu_interface: PhysAddr,
    },
    /// `GICv3` 通过系统寄存器访问 `CPU` 接口。
    GicV3 {
        /// `GICD` 的物理基址。
        distributor: PhysAddr,
        /// `GICR` 的物理区间，可包含多个不连续区间。查找本核重分发器时按区间遍历。
        redistributors: &'static [PhysRange],
    },
}

impl IrqchipConfig {
    pub(crate) fn mmio_ranges(self) -> impl Iterator<Item = PhysRange> {
        let (dist, cpu, redistributors) = match self {
            Self::GicV2 { distributor, cpu_interface } => (
                PhysRange::from(distributor, u64::SZ_4K),
                Some(PhysRange::from(cpu_interface, u64::SZ_8K)),
                [].as_slice(),
            ),
            Self::GicV3 { distributor, redistributors } => {
                (PhysRange::from(distributor, u64::SZ_64K), None, redistributors)
            },
        };
        core::iter::once(dist).chain(cpu).chain(redistributors.iter().copied())
    }
}

/// 一份内核镜像的编译期配置。
///
/// 内核二进制程序按核心组实现此 trait，通用配置来自 `moatargets` 的构建计划。
/// 每个实现须显式提供全部常量。
pub trait KernelConfig {
    /// 系统计数器频率，单位为 `Hz`，供内核在 tick 和时间之间换算。
    /// 值须非零，并与 `CNTFRQ_EL0` 一致。
    const COUNTER_FREQUENCY_HZ: u64;

    /// 平台指定的固件调用通道，与加载器配置一致，固件版本须高于 0.2。
    const PSCI_CONDUIT: PsciConduit;

    /// 额外的 `DMA` 缓存隔离对齐，单位为字节；`0` 表示无需额外对齐。
    /// 非零值须为 4 至 4096 字节的 2 的幂，并覆盖设备路径上的缓存行及写回粒度。
    const DMA_CACHE_ALIGNMENT: usize;

    /// `ASID` 的配置位宽，取 8 或 16，且不得超过组内任一核心支持的位宽。
    const ASID_BITS: u8;

    /// 按虚拟地址维护指令缓存的步长，单位为字节。
    /// 须为 4 字节至 128 KiB 之间的 2 的幂，且不超过本核 `CTR_EL0.IminLine` 表示的字节数。
    const ICACHE_MAINTENANCE_STEP_BYTES: u32;

    /// 按虚拟地址维护数据缓存的步长，单位为字节。
    /// 须为 4 字节至 128 KiB 之间的 2 的幂，且不超过本核 `CTR_EL0.DminLine` 表示的字节数。
    const DCACHE_MAINTENANCE_STEP_BYTES: u32;

    /// 该内核镜像启用的 `CPU` 能力。
    /// 启用 `has_cache_idc` 时，启动时须核验 `CTR`/`CLIDR`。
    const CPU_CAP: CpuCap;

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
    assert!(
        C::COUNTER_FREQUENCY_HZ != 0 && C::COUNTER_FREQUENCY_HZ <= u32::MAX as u64,
        "COUNTER_FREQUENCY_HZ must fit the nonzero 32-bit CNTFRQ_EL0 frequency"
    );
    assert!(
        C::DMA_CACHE_ALIGNMENT == 0
            || (C::DMA_CACHE_ALIGNMENT.is_power_of_two()
                && C::DMA_CACHE_ALIGNMENT >= usize::SZ_4
                && C::DMA_CACHE_ALIGNMENT <= usize::SZ_4K),
        "DMA_CACHE_ALIGNMENT must be zero or a power of two from 4 bytes to 4 KiB"
    );
    assert!(matches!(C::ASID_BITS, 8 | 16), "ASID_BITS must be 8 or 16");
    assert!(
        valid_cache_step(C::ICACHE_MAINTENANCE_STEP_BYTES),
        "ICACHE_MAINTENANCE_STEP_BYTES must be a power of two from 4 bytes to 128 KiB"
    );
    assert!(
        valid_cache_step(C::DCACHE_MAINTENANCE_STEP_BYTES),
        "DCACHE_MAINTENANCE_STEP_BYTES must be a power of two from 4 bytes to 128 KiB"
    );
    assert!(matches!(C::TIMER_INTID, 16..=31), "TIMER_INTID must be a GIC PPI (16..=31)");
    if let IrqchipConfig::GicV3 { .. } = C::IRQCHIP {
        assert!(C::CPU_CAP.has_gicv3, "GICv3 requires CPU_CAP.has_gicv3");
    }
}

/// 核对本核的硬件和固件配置，向加载器报告首个错误并停机。
#[moa_sec_macros::init]
pub(crate) fn check_kernel_config<C: KernelConfig>(bootinfo: &BootInfo) {
    let status = if !tick::check::<C>() {
        KernelBootStatus::COUNTER_FREQUENCY_MISMATCH
    } else if !psci::check::<C>() {
        KernelBootStatus::UNSUPPORTED_PSCI_VERSION
    } else if !cpucap::check::<C>() {
        KernelBootStatus::CPU_CAP_MISMATCH
    } else {
        return;
    };
    bootinfo.report_kernel_status(status);
    halt::halt();
}
