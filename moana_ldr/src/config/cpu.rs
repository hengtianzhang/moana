// SPDX-License-Identifier: Apache-2.0
//! 板型 CPU 映射与 affinity 查询。

use moa_boot::{BootInfo, PT_ENTRIES};
use moa_uapi::PhysRange;

use super::irqchip::SpiConfig;
use super::loader::LoaderConfig;
use crate::cpus::MPIDR_AFFINITY_MASK;
use crate::mmap::count_pud_tables;

/// 一个启动核心及其资源配置。
#[derive(Clone, Copy, Debug)]
pub struct CpuMapEntry {
    mpidr_affinity: u64,
    core_group: usize,
    domain_count: u32,
    ttbr0_pages: u64,
    rams: &'static [PhysRange],
    devices: &'static [PhysRange],
    spis: &'static [SpiConfig],
}

impl CpuMapEntry {
    /// 配置一个启动核，并根据私有 RAM 计算其 TTBR0 所需的 PGD 和 PUD 总页数。
    ///
    /// # Panics
    /// 调度域数量为零或超过 [`BootInfo::MAX_DOMAINS`] 时触发。
    /// 传入的任一私有 RAM 区间为空或超出 48 位低地址空间时触发。
    pub const fn new(
        mpidr_affinity: u64,
        core_group: usize,
        domain_count: u32,
        rams: &'static [PhysRange],
        devices: &'static [PhysRange],
        spis: &'static [SpiConfig],
    ) -> Self {
        assert!(domain_count > 0 && domain_count <= BootInfo::MAX_DOMAINS);
        let ttbr0_pages = 1 + count_pud_tables(rams, 0, &mut [false; PT_ENTRIES]);
        Self { mpidr_affinity, core_group, domain_count, ttbr0_pages, rams, devices, spis }
    }

    /// `MPIDR_EL1` 中 `Aff3` 至 `Aff0` 的位，保留其寄存器位置，每个核的值须唯一。
    pub const fn mpidr_affinity(&self) -> u64 {
        self.mpidr_affinity
    }

    /// 对应的内核配置组。
    pub const fn core_group(&self) -> usize {
        self.core_group
    }

    /// 本核开放的调度域数量。
    pub const fn domain_count(&self) -> u32 {
        self.domain_count
    }

    pub(crate) const fn ttbr0_pages(&self) -> u64 {
        self.ttbr0_pages
    }

    /// 分配给本核的私有 RAM，至少有一个区间，可包含多个不连续区间。
    /// 每个区间须由 [`LoaderConfig::LOADER_RAM`] 完整覆盖。
    pub const fn rams(&self) -> &'static [PhysRange] {
        self.rams
    }

    /// 提供给本核内核的设备 MMIO 物理区间，可包含多个不连续区间。
    /// 设备是否共享以及如何协调访问，由用户定义和管理。
    /// 设备区间须与 [`LoaderConfig::LOADER_RAM`] 互不重叠。
    /// 加载器设备由 [`LoaderConfig::SERIAL`] 和 [`moa_boot::BootConfig::IRQCHIP`] 指定。
    pub const fn devices(&self) -> &'static [PhysRange] {
        self.devices
    }

    /// 分配给本核的 SPI 及其触发方式。
    /// 加载器将这些编号写入本核的 [`BootInfo::spi_intids`]。
    pub const fn spis(&self) -> &'static [SpiConfig] {
        self.spis
    }
}

/// 板型 CPU 映射表的只读视图，表项下标是逻辑 CPU 编号。
#[derive(Debug)]
pub(crate) struct CpuMap {
    entries: &'static [CpuMapEntry],
}

impl CpuMap {
    /// 从板型配置的 CPU 表项构造只读映射。
    pub(crate) const fn new<C: LoaderConfig>() -> Self {
        Self { entries: C::CPU_MAP }
    }

    /// 根据硬件 affinity 查找逻辑 CPU 编号。
    pub(crate) const fn cpuid(&self, affinity: u64) -> Option<usize> {
        let mut cpuid = 0;
        while cpuid < self.entries.len() {
            if self.entries[cpuid].mpidr_affinity() == affinity {
                return Some(cpuid);
            }
            cpuid += 1;
        }
        None
    }
}

pub(super) const fn validate<C: LoaderConfig>() {
    let cpus = CpuMap::new::<C>();
    assert!(!cpus.entries.is_empty(), "CPU_MAP must contain at least one CPU");
    let mut index = 0;
    while index < cpus.entries.len() {
        let affinity = cpus.entries[index].mpidr_affinity();
        assert!(affinity & !MPIDR_AFFINITY_MASK == 0, "CPU_MAP contains non-affinity MPIDR bits");
        assert!(
            matches!(cpus.cpuid(affinity), Some(first) if first == index),
            "duplicate MPIDR affinity in CPU_MAP"
        );
        index += 1;
    }
}
