//! `KernelConfig` 的关联常量和配置约定。

use moa_boot::{PhysRange, PsciConduit};
use moa_cpucap::CpuCap;
use moa_uapi::PhysAddr;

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

/// 一份内核镜像的编译期配置。
///
/// 内核二进制程序按核心组实现此 trait，通用配置来自 `moatargets` 的构建计划。
/// 每个实现须显式提供全部常量。
pub trait KernelConfig {
    /// 系统计数器频率，单位为 `Hz`，供内核在 tick 和时间之间换算。
    /// 值须非零，并与 `CNTFRQ_EL0` 一致。
    const COUNTER_FREQUENCY_HZ: u64;

    /// 平台指定的固件调用通道，与加载器配置一致。
    const PSCI_CONDUIT: PsciConduit;

    /// 额外的 `DMA` 缓存隔离对齐，单位为字节；`0` 表示无需额外对齐。
    const DMA_CACHE_ALIGNMENT: usize;

    /// `ASID` 的配置位宽，可小于硬件上限，组内每个核心均须满足。
    const ASID_BITS: u8;

    /// 按虚拟地址维护指令缓存的步长，单位为字节。
    /// 须为非零的 2 的幂，且不超过本核有效的 `CTR_EL0.IminLine` 所表示的字节数。
    const ICACHE_MAINTENANCE_STEP_BYTES: u32;

    /// 按虚拟地址维护数据缓存的步长，单位为字节。
    /// 须为非零的 2 的幂，且不超过本核有效的 `CTR_EL0.DminLine` 所表示的字节数。
    const DCACHE_MAINTENANCE_STEP_BYTES: u32;

    /// 该内核镜像启用的 `CPU` 能力。
    /// 启用 `has_cache_idc` 时，启动时须核验 `CTR`/`CLIDR`。
    const CPU_CAP: CpuCap;

    /// `EL1` 虚拟定时器（`CNTV`）的 `GIC` PPI INTID，范围为 16 至 31。
    /// 由内核二进制程序按板型填写。
    const TIMER_INTID: u16;

    /// 由内核二进制程序按板型填写的中断控制器类型和寄存器布局。
    const IRQCHIP: IrqchipConfig;
}

/// 由 `#[moana::runtime]` 在绑定板型时校验内核静态配置。
#[doc(hidden)]
pub const fn __validate<C: KernelConfig>() {
    assert!(matches!(C::TIMER_INTID, 16..=31), "TIMER_INTID must be a GIC PPI (16..=31)");
}
