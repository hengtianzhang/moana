// SPDX-License-Identifier: Apache-2.0
//! 加载器和内核共享的中断编号及控制器物理布局。

use moa_sizes::Sizes;
use moa_uapi::{PhysAddr, PhysRange};

use crate::{MmioRanges, const_mmio_table};

/// 首个私有外设中断（PPI）的 INTID。更小的编号属于 SGI。
pub const FIRST_PPI: usize = 16;

/// 首个共享外设中断（SPI）的 INTID。
pub const FIRST_SPI: usize = 32;

/// 常规 INTID 的排他上界，1020 至 1023 为特殊编号。
pub const MAX_GIC_IRQS: u32 = 1020;

/// 首个物理 LPI 的 INTID。
pub const FIRST_LPI: u32 = 8192;

/// `GICv3` 的 24 位硬件中断号空间的排他上界。
pub const LPI_INTID_LIMIT: u32 = 1 << 24;

/// `GICv2` 分发器和 CPU 接口的物理寄存器布局。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GicV2Config {
    distributor: PhysAddr,
    cpu_interface: PhysAddr,
}

impl GicV2Config {
    /// `GICD_ITARGETSR` 为每条 SPI 提供的 CPU 目标位数。
    pub const MAX_CPUS: usize = 8;

    /// 已启用中断的优先级。
    pub const DEFAULT_PRIORITY: u8 = 0xa0;

    /// 挂起的 SGI 保持在控制器中，直到恢复其默认优先级。
    pub const MASKED_SGI_PRIORITY: u8 = u8::MAX;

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

const impl MmioRanges<Self> for GicV2Config {
    fn mmio_ranges(config: &Self) -> &[PhysRange] {
        const_mmio_table(&[&[
            PhysRange::from(config.distributor, u64::SZ_4K),
            PhysRange::from(config.cpu_interface, u64::SZ_8K),
        ]])
    }
}

/// `GICv3` 分发器和重分发器的物理寄存器布局。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GicV3Config {
    distributor: PhysAddr,
    redistributors: &'static [PhysRange],
}

impl GicV3Config {
    const REDISTRIBUTOR_BYTES: u64 = u64::SZ_128K;

    /// 使用分发器基址和按逻辑 CPU 编号排列的重分发器区间构造配置。
    ///
    /// # Panics
    /// 区间表为空、区间起点未按 64 KiB 对齐，或区间不足 128 KiB 时触发。
    pub const fn new(distributor: PhysAddr, redistributors: &'static [PhysRange]) -> Self {
        assert!(!redistributors.is_empty(), "GICv3 requires at least one redistributor range");
        let mut remaining = redistributors;
        while let Some((range, rest)) = remaining.split_first() {
            let start = range.start.value();
            let end = range.end.value();
            assert!(
                moa_align::is_aligned(start, u64::SZ_64K)
                    && end >= start
                    && end - start >= Self::REDISTRIBUTOR_BYTES,
                "invalid GICv3 redistributor range"
            );
            remaining = rest;
        }
        Self { distributor, redistributors }
    }

    /// 按物理地址顺序构造 `N` 个连续的 128 KiB 重分发器窗口。
    ///
    /// # Panics
    /// 窗口的排他终点超出 `u64` 时触发。
    pub const fn contiguous_redistributors<const N: usize>(mut base: PhysAddr) -> [PhysRange; N] {
        let mut ranges = [PhysRange::from(base, 0); N];
        let mut index = 0;
        while index < N {
            let range = PhysRange::from(base, Self::REDISTRIBUTOR_BYTES);
            base = range.end;
            ranges[index] = range;
            index += 1;
        }
        ranges
    }

    /// 分发器物理基址。
    pub const fn distributor(&self) -> PhysAddr {
        self.distributor
    }

    /// 重分发器物理区间，表项下标为逻辑 CPU 编号。
    pub const fn redistributors(&self) -> &'static [PhysRange] {
        self.redistributors
    }
}

const impl MmioRanges<Self> for GicV3Config {
    fn mmio_ranges(config: &Self) -> &[PhysRange] {
        const_mmio_table(&[
            &[PhysRange::from(config.distributor, u64::SZ_64K)],
            config.redistributors,
        ])
    }
}

/// 板型的中断控制器版本和物理寄存器布局。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IrqchipConfig {
    /// `GICv2` 使用 MMIO 访问 CPU 接口。
    /// `irqchip_data` 按逻辑核号存放每核一个字节的目标掩码。
    GicV2(GicV2Config),
    /// `GICv3` 使用系统寄存器访问 CPU 接口。
    /// `irqchip_data` 存放 [`BootIts`](crate::BootIts) 记录。
    GicV3(GicV3Config),
}

impl IrqchipConfig {
    /// 返回中断控制器的 GIC 架构版本。
    pub const fn version(&self) -> u8 {
        match self {
            Self::GicV2(_) => 2,
            Self::GicV3(_) => 3,
        }
    }
}
