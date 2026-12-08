// SPDX-License-Identifier: Apache-2.0
//! 加载器和内核共享的中断控制器物理布局。

use moa_sizes::Sizes;
use moa_uapi::{PhysAddr, PhysRange};

use crate::{MmioRanges, const_mmio_table};

/// 首个共享外设中断（SPI）的 INTID。
pub const FIRST_SPI: usize = 32;

/// 常规 INTID 的排他上界，1020 至 1023 为特殊编号。
pub const MAX_GIC_IRQS: u32 = 1020;

/// `GICv2` 分发器和 CPU 接口的物理寄存器布局。
#[derive(Clone, Copy, Debug)]
pub struct GicV2Config {
    distributor: PhysAddr,
    cpu_interface: PhysAddr,
}

impl GicV2Config {
    /// `GICD_ITARGETSR` 为每条 SPI 提供的 CPU 目标位数。
    pub const MAX_CPUS: usize = u8::BITS as usize;

    /// 以 4 KiB 的 `GICD` 和 8 KiB 的 `GICC` 窗口基址构造配置。
    pub const fn new(distributor: PhysAddr, cpu_interface: PhysAddr) -> Self {
        Self { distributor, cpu_interface }
    }

    /// 分发器物理基址。
    pub const fn distributor(&self) -> PhysAddr {
        self.distributor
    }

    /// CPU 接口物理基址。
    pub const fn cpu_interface(&self) -> PhysAddr {
        self.cpu_interface
    }
}

impl const MmioRanges<Self> for GicV2Config {
    fn mmio_ranges(config: &Self) -> &[PhysRange] {
        const_mmio_table(&[&[
            PhysRange::from(config.distributor, u64::SZ_4K),
            PhysRange::from(config.cpu_interface, u64::SZ_8K),
        ]])
    }
}

/// `GICv3` 分发器和重分发器的物理寄存器布局。
#[derive(Clone, Copy, Debug)]
pub struct GicV3Config {
    distributor: PhysAddr,
    redistributors: &'static [PhysRange],
    redistributor_stride: usize,
}

impl GicV3Config {
    /// 以 64 KiB 的 `GICD` 窗口基址和可不连续的 `GICR` 区间构造配置。
    /// 重分发器间距以字节为单位，零表示由驱动根据 `GICR_TYPER` 推导。
    ///
    /// # Panics
    /// 重分发器区间表为空，或非零间距小于 128 KiB 或未按 64 KiB 对齐时触发。
    pub const fn new(
        distributor: PhysAddr,
        redistributors: &'static [PhysRange],
        redistributor_stride: usize,
    ) -> Self {
        assert!(!redistributors.is_empty(), "GICv3 requires at least one redistributor range");
        assert!(
            redistributor_stride == 0
                || (redistributor_stride >= usize::SZ_128K
                    && moa_align::is_aligned(redistributor_stride, usize::SZ_64K)),
            "invalid GICv3 redistributor stride"
        );
        Self { distributor, redistributors, redistributor_stride }
    }

    /// 分发器物理基址。
    pub const fn distributor(&self) -> PhysAddr {
        self.distributor
    }

    /// 重分发器物理窗口。
    pub const fn redistributors(&self) -> &'static [PhysRange] {
        self.redistributors
    }

    /// 板型指定的帧间距。零表示从硬件布局推导。
    pub const fn redistributor_stride(&self) -> usize {
        self.redistributor_stride
    }
}

impl const MmioRanges<Self> for GicV3Config {
    fn mmio_ranges(config: &Self) -> &[PhysRange] {
        const_mmio_table(&[
            &[PhysRange::from(config.distributor, u64::SZ_64K)],
            config.redistributors,
        ])
    }
}

/// 板型的中断控制器版本和物理寄存器布局。
#[derive(Clone, Copy, Debug)]
pub enum IrqchipConfig {
    /// `GICv2` 使用 MMIO 访问 CPU 接口。
    /// `irqchip_data` 按逻辑核号存放每核一个字节的目标掩码。
    GicV2(GicV2Config),
    /// `GICv3` 使用系统寄存器访问 CPU 接口。
    /// [`BootInfo::irqchip_local_base`](crate::BootInfo::irqchip_local_base) 记录本核重分发器基址。
    /// `irqchip_data` 为空。
    GicV3(GicV3Config),
}
