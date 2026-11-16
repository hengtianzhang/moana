//! QEMU virt 的执行配置、固定内存布局和环境约束。

use moa_sizes::Sizes;

use crate::{BoardInfo, ConfigError, Range, Switch, Topology};

/// `QEMU` `virt` 的 `RAM` 起始物理地址。
const RAM_BASE: u64 = 0x4000_0000;

/// `QEMU` `virt` 直接 -`kernel` 加载裸镜像的物理地址：`RAM` 起始之后 512 `KiB`。
pub(crate) const KERNEL_LOAD_ADDRESS: u64 = RAM_BASE + u64::SZ_512K;

/// `QEMU` `virt` 执行契约；不能从 `CPU` 型号自动推导能力选择。
///
/// `virt` 只适用于恰好一个核心组的板型，
/// `CPU` 型号取自该核心组的 [`crate::CoreGroup::model`]。
#[derive(Clone, Copy, Debug)]
pub struct Qemu {
    /// 可执行文件名。
    pub executable: &'static str,
    /// 最低 `QEMU` 版本。
    pub minimum_version: &'static str,
    /// 固定机器版本。
    pub machine: &'static str,
    /// 加速器。
    pub accelerator: &'static str,
    /// `TCG` 线程模式。
    pub tcg_thread: &'static str,
    /// `GIC` 版本。
    pub gic_version: u8,
    /// 暴露安全扩展。
    pub secure: Switch,
    /// 暴露虚拟化扩展；不单独决定入口 `EL`。
    pub virtualization: Switch,
    /// 允许高位 `MMIO`。
    pub highmem: Switch,
    /// 是否启用 `ITS`。
    pub its: Switch,
    /// `IOMMU` 模式。
    pub iommu: &'static str,
    /// `CPU` 数量范围，不得超过板型核心数。
    pub cpus: Range,
    /// 内存范围，`MiB`。
    pub memory_mib: Range,
    /// 固定拓扑。
    pub topology: Topology,
}

impl Qemu {
    /// 校验 virt 的核心组、拓扑、运行范围和裸镜像加载地址。
    pub(crate) fn validate(self, board: &BoardInfo) -> Result<(), ConfigError> {
        // QEMU virt 只能指定一种 -cpu。
        let [core] = board.cores else {
            return Err(ConfigError::Cores);
        };
        let topology = self
            .topology
            .sockets
            .checked_mul(self.topology.clusters)
            .and_then(|n| n.checked_mul(self.topology.threads));
        let Some(factor) = topology.filter(|&n| n > 0) else {
            return Err(ConfigError::CpuRange);
        };
        if self.cpus.max > core.cores
            || self.cpus.min == 0
            || !self.cpus.contains(self.cpus.default)
            || !self.cpus.contains(self.cpus.max)
            || !self.cpus.min.is_multiple_of(factor)
            || (self.cpus.min != self.cpus.max && !self.cpus.step.is_multiple_of(factor))
            || (self.gic_version == 2 && self.cpus.max > 8)
        {
            return Err(ConfigError::CpuRange);
        }
        if self.memory_mib.min == 0
            || !self.memory_mib.contains(self.memory_mib.default)
            || !self.memory_mib.contains(self.memory_mib.max)
        {
            return Err(ConfigError::MemoryRange);
        }
        let ram_end = u64::try_from(self.memory_mib.max)
            .ok()
            .and_then(|mib| mib.checked_mul(u64::SZ_1M))
            .and_then(|bytes| bytes.checked_add(RAM_BASE))
            .ok_or(ConfigError::MemoryRange)?;
        if ram_end > 1u64 << core.parameters.pa_bits
            || (self.highmem == Switch::Off && ram_end > u64::SZ_4G)
        {
            return Err(ConfigError::MemoryRange);
        }
        if board.kernel_load_address != KERNEL_LOAD_ADDRESS {
            return Err(ConfigError::LoadAddress);
        }
        Ok(())
    }

    /// 只检查运行参数是否落在本配置范围内；调用方须已完成板型校验。
    pub(crate) const fn check_run(self, cpus: usize, memory_mib: usize) -> Result<(), ConfigError> {
        if !self.cpus.contains(cpus) {
            return Err(ConfigError::RuntimeCpus(cpus));
        }
        if !self.memory_mib.contains(memory_mib) {
            return Err(ConfigError::RuntimeMemory(memory_mib));
        }
        Ok(())
    }
}
