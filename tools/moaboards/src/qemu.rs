//! QEMU virt 的执行配置、固定内存布局和环境约束。

use moa_sizes::Sizes;

use crate::{BoardInfo, BuildPlan, ConfigError, Cpu};

/// `QEMU` `virt` 的 `RAM` 起始物理地址。
const RAM_BASE: u64 = 0x4000_0000;

/// `QEMU` `virt` 直接 -`kernel` 加载裸镜像的物理地址：`RAM` 起始之后 512 `KiB`。
pub(crate) const KERNEL_LOAD_ADDRESS: u64 = RAM_BASE + u64::SZ_512K;

/// QEMU virt 按 GIC 目标列表宽度分配 MPIDR，与 `-smp` 的簇边界独立。
const fn cpu_mpidr(index: usize, gic_version: u8) -> u64 {
    let target_list_bits = if gic_version == 2 { 8 } else { 16 };
    let aff1 = index / target_list_bits;
    let aff0 = index % target_list_bits;
    ((aff1 as u64) << 8) | aff0 as u64
}

/// 构造同构 virt 板型的逐核列表。
pub(crate) const fn cpus<const N: usize>(gic_version: u8) -> [Cpu; N] {
    let mut cpus = [Cpu { mpidr_affinity: 0, core_group: 0 }; N];
    let mut index = 0;
    while index < N {
        cpus[index].mpidr_affinity = cpu_mpidr(index, gic_version);
        index += 1;
    }
    cpus
}

/// 允许运行时选择的整数范围。
#[derive(Clone, Copy, Debug)]
pub struct Range {
    /// 未提供运行值时使用。
    pub default: usize,
    /// 闭区间下界。
    pub min: usize,
    /// 闭区间上界。
    pub max: usize,
    /// 合法值为 `min` + `n` * `step`。
    pub step: usize,
}

impl Range {
    /// 检查运行值，步长为零的配置不接受任何值。
    pub const fn contains(self, value: usize) -> bool {
        self.step != 0
            && value >= self.min
            && value <= self.max
            && (value - self.min).is_multiple_of(self.step)
    }
}

/// `QEMU` 的 `-smp` 维度；每簇核心数由运行 `CPU` 数除以三者乘积得到。
#[derive(Clone, Copy, Debug)]
pub struct QemuTopology {
    /// 插槽数。
    pub sockets: usize,
    /// 每插槽簇数。
    pub clusters_per_socket: usize,
    /// 每核心线程数。
    pub threads_per_core: usize,
}

/// 显式的配置开关。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Switch {
    /// 开启。
    On,
    /// 关闭。
    Off,
}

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
    pub topology: QemuTopology,
}

impl Qemu {
    /// 校验 virt 的核心组、拓扑、运行范围和裸镜像加载地址。
    pub(crate) fn validate(self, board: &BoardInfo) -> Result<(), ConfigError> {
        // QEMU virt 只能指定一种 -cpu。
        let [core] = board.core_groups else {
            return Err(ConfigError::Cores);
        };
        let topology = self
            .topology
            .sockets
            .checked_mul(self.topology.clusters_per_socket)
            .and_then(|n| n.checked_mul(self.topology.threads_per_core));
        let Some(factor) = topology.filter(|&n| n > 0) else {
            return Err(ConfigError::CpuRange);
        };
        if self.cpus.max > board.cpus.len()
            || self.cpus.min == 0
            || !self.cpus.contains(self.cpus.default)
            || !self.cpus.contains(self.cpus.max)
            || !self.cpus.min.is_multiple_of(factor)
            || (self.cpus.min != self.cpus.max && !self.cpus.step.is_multiple_of(factor))
            || !board.cpus.len().is_multiple_of(factor)
            || (self.gic_version == 2 && self.cpus.max > 8)
        {
            return Err(ConfigError::CpuRange);
        }
        if board
            .cpus
            .iter()
            .enumerate()
            .any(|(index, cpu)| cpu.mpidr_affinity != cpu_mpidr(index, self.gic_version))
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
        if board.kernel_load_address != Some(KERNEL_LOAD_ADDRESS) {
            return Err(ConfigError::LoadAddress);
        }
        Ok(())
    }

    /// 取得已校验的运行配置中每簇处理器数，含 SMT 线程。
    pub(crate) const fn cpus_per_cluster(self, cpus: usize) -> usize {
        cpus / (self.topology.sockets * self.topology.clusters_per_socket)
    }

    /// 只检查处理器数量，调用方须已完成板型校验。
    pub(crate) const fn check_cpu_count(self, cpus: usize) -> Result<(), ConfigError> {
        if !self.cpus.contains(cpus) {
            return Err(ConfigError::RuntimeCpus(cpus));
        }
        Ok(())
    }

    /// 只检查运行参数是否落在本配置范围内；调用方须已完成板型校验。
    pub(crate) const fn check_run(self, cpus: usize, memory_mib: usize) -> Result<(), ConfigError> {
        if let Err(error) = self.check_cpu_count(cpus) {
            return Err(error);
        }
        if !self.memory_mib.contains(memory_mib) {
            return Err(ConfigError::RuntimeMemory(memory_mib));
        }
        Ok(())
    }
}

impl BoardInfo {
    /// 检查运行参数，不能越过 `board` 给出的范围及步长。
    ///
    /// # Errors
    /// 板型没有 `QEMU` 配置，或 `CPU` 数、内存超出范围时返回错误。
    pub fn validate_run(self, cpus: usize, memory_mib: usize) -> Result<(), ConfigError> {
        self.validate()?;
        let qemu = self.qemu.ok_or(ConfigError::NoQemu)?;
        qemu.check_run(cpus, memory_mib)
    }
}

impl BuildPlan {
    /// 取得所选 QEMU CPU 数对应的逐核拓扑。
    ///
    /// 每项依次为插槽号、插槽内簇号和处理器，顺序与 QEMU 的 CPU 索引一致。
    ///
    /// # Errors
    ///
    /// 板型没有 QEMU 配置，或 CPU 数超出允许范围时返回错误。
    pub fn qemu_cpu_topology(
        self,
        cpus: usize,
    ) -> Result<impl Iterator<Item = (usize, usize, Cpu)>, ConfigError> {
        let board = self.board();
        let qemu = board.qemu.ok_or(ConfigError::NoQemu)?;
        qemu.check_cpu_count(cpus)?;
        let width = qemu.cpus_per_cluster(cpus);
        let clusters_per_socket = qemu.topology.clusters_per_socket;
        Ok(board.cpus[..cpus].iter().copied().enumerate().map(move |(index, cpu)| {
            let cluster = index / width;
            (cluster / clusters_per_socket, cluster % clusters_per_socket, cpu)
        }))
    }

    /// 校验运行参数并生成完整 QEMU 板型、拓扑与内存参数。
    /// 内存接受整数及可选的 `K`/`M`/`G`/`T` 后缀（不区分大小写），使用二进制单位。
    /// 无后缀时与 QEMU 一致，按 `MiB` 解释；输出统一为显式 `M` 后缀。
    ///
    /// # Errors
    /// 板型没有 QEMU 配置，或内存格式、容量、CPU 范围、拓扑不满足板型约定时拒绝运行。
    pub fn qemu_args(self, cpus: usize, memory: &str) -> Result<Vec<String>, ConfigError> {
        let board = self.board();
        let qemu = board.qemu.ok_or(ConfigError::NoQemu)?;
        let (digits, unit) = match memory.as_bytes().last() {
            Some(b'K' | b'k') => (&memory[..memory.len() - 1], u64::SZ_1K),
            Some(b'M' | b'm') => (&memory[..memory.len() - 1], u64::SZ_1M),
            Some(b'G' | b'g') => (&memory[..memory.len() - 1], u64::SZ_1G),
            Some(b'T' | b't') => (&memory[..memory.len() - 1], u64::SZ_1T),
            _ => (memory, u64::SZ_1M),
        };
        // `u64::from_str` 接受前导 `+`，这里只允许十进制数字。
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(ConfigError::MemoryRange);
        }
        let bytes = digits
            .parse::<u64>()
            .ok()
            .and_then(|v| v.checked_mul(unit))
            .ok_or(ConfigError::MemoryRange)?;
        if !bytes.is_multiple_of(u64::SZ_1M) {
            return Err(ConfigError::MemoryRange);
        }
        let mib = usize::try_from(bytes / u64::SZ_1M).map_err(|_| ConfigError::MemoryRange)?;
        // 构建计划已完成板型校验，这里只检查运行范围。
        qemu.check_run(cpus, mib)?;
        // 构建计划已校验 QEMU 板型恰好有一个核心组。
        let cpu = board.core_groups[0].model;
        let switch = |s| if s == Switch::On { "on" } else { "off" };
        let machine = format!(
            "{},gic-version={},secure={},virtualization={},highmem={},its={},iommu={}",
            qemu.machine,
            qemu.gic_version,
            switch(qemu.secure),
            switch(qemu.virtualization),
            switch(qemu.highmem),
            switch(qemu.its),
            qemu.iommu
        );
        let topology = qemu.topology;
        let cores = qemu.cpus_per_cluster(cpus) / topology.threads_per_core;
        let smp = format!(
            "cpus={cpus},maxcpus={cpus},sockets={},clusters={},cores={cores},threads={}",
            topology.sockets, topology.clusters_per_socket, topology.threads_per_core
        );
        Ok(vec![
            "-M".into(),
            machine,
            "-cpu".into(),
            cpu.into(),
            "-accel".into(),
            format!("{},thread={}", qemu.accelerator, qemu.tcg_thread),
            "-smp".into(),
            smp,
            "-m".into(),
            format!("{mib}M"),
        ])
    }
}
