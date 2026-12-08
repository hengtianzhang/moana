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
}

impl GicV3Config {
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
                    && end - start >= u64::SZ_128K,
                "invalid GICv3 redistributor range"
            );
            remaining = rest;
        }
        Self { distributor, redistributors }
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
    /// `irqchip_data` 为空。
    GicV3(GicV3Config),
}
