// SPDX-License-Identifier: Apache-2.0
//! 板型 CPU 映射与 affinity 查询。

use moa_boot::PhysRange;

use super::loader::LoaderConfig;

/// 一个启动核心及其资源配置。
#[derive(Clone, Copy, Debug)]
pub struct CpuMapEntry {
    /// `MPIDR_EL1` 中 `Aff3` 至 `Aff0` 的位，保留其寄存器位置。
    pub mpidr_affinity: u64,
    /// 对应的内核配置组。
    pub core_group: usize,
    /// 分配给本核的私有 RAM，可包含多个不连续区间。
    /// 每个区间须由 [`LoaderConfig::LOADER_RAM`] 完整覆盖。
    pub ram: &'static [PhysRange],
    /// 提供给本核内核的设备 MMIO 物理区间，可包含多个不连续区间。
    /// 设备是否共享以及如何协调访问，由用户定义和管理。
    /// 设备区间须与 [`LoaderConfig::LOADER_RAM`] 互不重叠。
    /// 加载器自身使用的设备由 [`LoaderConfig::SERIAL`] 和 [`LoaderConfig::IRQCHIP`] 指定。
    pub devices: &'static [PhysRange],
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
            if self.entries[cpuid].mpidr_affinity == affinity {
                return Some(cpuid);
            }
            cpuid += 1;
        }
        None
    }
}
