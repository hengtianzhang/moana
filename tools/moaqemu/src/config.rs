//! Execution configuration, fixed memory layout, and environmental constraints of QEMU virt.

use moa_sizes::Sizes;
use moatargets::{Cpu, TargetId, TargetSpec};

use crate::{QemuError, profiles};

/// QEMU virt allocates MPIDR based on GIC target list width, independently of the
/// cluster boundary set by `-smp`.
const fn cpu_mpidr(index: usize, gic_version: u8) -> u64 {
    let target_list_bits = if gic_version == 2 { 8 } else { 16 };
    let aff1 = index / target_list_bits;
    let aff0 = index % target_list_bits;
    ((aff1 as u64) << 8) | aff0 as u64
}

/// Integer range selected at runtime.
#[derive(Clone, Copy, Debug)]
pub struct Range {
    /// Used when run-time values are not provided.
    pub default: usize,
    /// Lower bound of a closed interval.
    pub min: usize,
    /// Upper bound of a closed interval.
    pub max: usize,
    /// Valid values are `min` + `n` * `step`.
    pub step: usize,
}

impl Range {
    /// Check the run value. Configurations with a step size of zero accept no values.
    pub const fn contains(self, value: usize) -> bool {
        self.step != 0
            && value >= self.min
            && value <= self.max
            && (value - self.min).is_multiple_of(self.step)
    }
}

/// `QEMU` `-smp` topology. Divide the active CPU count by the product of these three dimensions to
/// get the core count per cluster.
#[derive(Clone, Copy, Debug)]
pub struct QemuTopology {
    /// Number of sockets.
    pub sockets: usize,
    /// Clusters per socket.
    pub clusters_per_socket: usize,
    /// Threads per core.
    pub threads_per_core: usize,
}

/// Explicit configuration switch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Switch {
    /// Enabled.
    On,
    /// Disabled.
    Off,
}

/// QEMU `virt` deployment configuration for a target with a single core group.
#[derive(Clone, Copy, Debug)]
pub struct Qemu {
    /// The run configuration corresponds to the target.
    pub target: TargetSpec,
    /// Executable filename.
    pub executable: &'static str,
    /// Minimum `QEMU` version.
    pub minimum_version: &'static str,
    /// Pinned machine version.
    pub machine: &'static str,
    /// Accelerator.
    pub accelerator: &'static str,
    /// `TCG` thread mode.
    pub tcg_thread: &'static str,
    /// Expose security extensions.
    pub secure: Switch,
    /// Expose virtualization extensions. This setting alone does not determine the entry `EL`.
    pub virtualization: Switch,
    /// Allow high MMIO.
    pub highmem: Switch,
    /// Whether `ITS` is enabled.
    pub its: Switch,
    /// `IOMMU` mode.
    pub iommu: &'static str,
    /// Allowed CPU count range, bounded by the number of cores on the target.
    pub cpus: Range,
    /// Memory range, in MiB.
    pub memory_mib: Range,
    /// Fixed topology.
    pub topology: QemuTopology,
}

impl Qemu {
    /// The starting physical address of `virt`'s RAM.
    pub const RAM_BASE: u64 = 0x4000_0000;

    /// The default physical entry point for Moana's `virt` loader is 512
    /// KiB above the start of RAM.
    pub const KERNEL_LOAD_ADDRESS: u64 = Self::RAM_BASE + u64::SZ_512K;

    /// Find the running configuration for a specified target.
    #[expect(
        clippy::match_wildcard_for_single_variants,
        reason = "targets without a QEMU configuration return None"
    )]
    pub const fn for_target(target: TargetId) -> Option<Self> {
        match target {
            TargetId::QemuVirtCortexA53Up => Some(profiles::A53_UP),
            TargetId::QemuVirtCortexA53 => Some(profiles::A53),
            TargetId::QemuVirtCortexA72 => Some(profiles::A72),
            TargetId::QemuVirtCortexA76 => Some(profiles::A76),
            TargetId::QemuVirtCortexA76NoCap => Some(profiles::A76_NOCAP),
            _ => None,
        }
    }

    /// Validate the target and `virt` core group, topology, and runtime scope.
    ///
    /// # Errors
    ///
    /// Returns an error when the target parameter is invalid, or when the core group, topology, and
    /// runtime range do not conform to the constraints of `virt`.
    pub fn validate(self) -> Result<(), QemuError> {
        let target = self.target;
        target.validate().map_err(QemuError::Target)?;
        let gic_version = target.irqchip.version();
        // QEMU virt can specify only one -cpu.
        let [core] = target.core_groups else {
            return Err(QemuError::CoreGroups);
        };
        let topology = self
            .topology
            .sockets
            .checked_mul(self.topology.clusters_per_socket)
            .and_then(|n| n.checked_mul(self.topology.threads_per_core));
        let Some(factor) = topology.filter(|&n| n > 0) else {
            return Err(QemuError::CpuRange);
        };
        if self.cpus.max > target.cpus.len()
            || self.cpus.min == 0
            || !self.cpus.contains(self.cpus.default)
            || !self.cpus.contains(self.cpus.max)
            || !self.cpus.min.is_multiple_of(factor)
            || (self.cpus.min != self.cpus.max && !self.cpus.step.is_multiple_of(factor))
            || !target.cpus.len().is_multiple_of(factor)
            || (gic_version == 2 && self.cpus.max > 8)
        {
            return Err(QemuError::CpuRange);
        }
        if target
            .cpus
            .iter()
            .enumerate()
            .any(|(index, cpu)| cpu.mpidr_affinity != cpu_mpidr(index, gic_version))
        {
            return Err(QemuError::CpuRange);
        }
        if self.memory_mib.min == 0
            || !self.memory_mib.contains(self.memory_mib.default)
            || !self.memory_mib.contains(self.memory_mib.max)
        {
            return Err(QemuError::MemoryRange);
        }
        let ram_end = (self.memory_mib.max as u64)
            .checked_mul(u64::SZ_1M)
            .and_then(|bytes| bytes.checked_add(Self::RAM_BASE))
            .ok_or(QemuError::MemoryRange)?;
        if ram_end > 1u64 << core.parameters.pa_bits
            || (self.highmem == Switch::Off && ram_end > u64::SZ_4G)
        {
            return Err(QemuError::MemoryRange);
        }
        Ok(())
    }

    /// Get the number of processors per cluster from the validated runtime
    /// configuration, including SMT threads.
    const fn cpus_per_cluster(self, cpus: usize) -> usize {
        cpus / (self.topology.sockets * self.topology.clusters_per_socket)
    }

    /// Only checks the number of processors. The caller must have completed target validation.
    const fn check_cpu_count(self, cpus: usize) -> Result<(), QemuError> {
        if !self.cpus.contains(cpus) {
            return Err(QemuError::RuntimeCpus(cpus));
        }
        Ok(())
    }

    /// Only verify that the runtime parameters fall within the range of this configuration. The
    /// caller must have completed target validation.
    const fn check_run(self, cpus: usize, memory_mib: usize) -> Result<(), QemuError> {
        if let Err(error) = self.check_cpu_count(cpus) {
            return Err(error);
        }
        if !self.memory_mib.contains(memory_mib) {
            return Err(QemuError::RuntimeMemory(memory_mib));
        }
        Ok(())
    }

    /// Check if the runtime parameters are within the configured range and satisfy the step size.
    ///
    /// # Errors
    ///
    /// Returns an error if the configuration is invalid or if the CPU count and
    /// memory exceed the valid range.
    pub fn validate_run(self, cpus: usize, memory_mib: usize) -> Result<(), QemuError> {
        self.validate()?;
        self.check_run(cpus, memory_mib)
    }

    /// Return the per-core topology for the selected QEMU CPU count.
    ///
    /// Each entry gives the socket, cluster within the socket, and
    /// processor, in QEMU CPU index order.
    ///
    /// # Errors
    ///
    /// Returns an error if the configuration is invalid or the number of CPUs
    /// exceeds the allowed range.
    pub fn cpu_topology(
        self,
        cpus: usize,
    ) -> Result<impl Iterator<Item = (usize, usize, Cpu)>, QemuError> {
        self.validate()?;
        self.check_cpu_count(cpus)?;
        let width = self.cpus_per_cluster(cpus);
        let clusters_per_socket = self.topology.clusters_per_socket;
        Ok(self.target.cpus[..cpus].iter().copied().enumerate().map(move |(index, cpu)| {
            let cluster = index / width;
            (cluster / clusters_per_socket, cluster % clusters_per_socket, cpu)
        }))
    }

    /// Validate runtime parameters and generate complete QEMU target, topology, and memory
    /// configuration. Memory accepts integers along with optional `K`/`M`/`G`/`T` suffixes
    /// (case-insensitive), using binary units. Without a suffix, aligns with QEMU. Interpreted as
    /// MiB. Output consistently uses explicit `M` suffix.
    ///
    /// # Errors
    ///
    /// Returns an error if the configuration is invalid, or if the memory format, size, or CPU
    /// count is out of the specified range.
    pub fn args(self, cpus: usize, memory: &str) -> Result<Vec<String>, QemuError> {
        self.validate()?;
        let (digits, unit) = match memory.as_bytes().last() {
            Some(b'K' | b'k') => (&memory[..memory.len() - 1], u64::SZ_1K),
            Some(b'M' | b'm') => (&memory[..memory.len() - 1], u64::SZ_1M),
            Some(b'G' | b'g') => (&memory[..memory.len() - 1], u64::SZ_1G),
            Some(b'T' | b't') => (&memory[..memory.len() - 1], u64::SZ_1T),
            _ => (memory, u64::SZ_1M),
        };
        // `u64::from_str` accepts a leading `+`, but here only decimal digits are allowed.
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(QemuError::MemoryRange);
        }
        let bytes = digits
            .parse::<u64>()
            .ok()
            .and_then(|v| v.checked_mul(unit))
            .ok_or(QemuError::MemoryRange)?;
        if !bytes.is_multiple_of(u64::SZ_1M) {
            return Err(QemuError::MemoryRange);
        }
        let mib = usize::try_from(bytes / u64::SZ_1M).map_err(|_| QemuError::MemoryRange)?;
        self.check_run(cpus, mib)?;
        let switch = |s| if s == Switch::On { "on" } else { "off" };
        let machine = format!(
            "{},gic-version={},secure={},virtualization={},highmem={},its={},iommu={}",
            self.machine,
            self.target.irqchip.version(),
            switch(self.secure),
            switch(self.virtualization),
            switch(self.highmem),
            switch(self.its),
            self.iommu
        );
        let topology = self.topology;
        let cores = self.cpus_per_cluster(cpus) / topology.threads_per_core;
        let smp = format!(
            "cpus={cpus},maxcpus={cpus},sockets={},clusters={},cores={cores},threads={}",
            topology.sockets, topology.clusters_per_socket, topology.threads_per_core
        );
        Ok(vec![
            "-M".into(),
            machine,
            "-cpu".into(),
            self.target.core_groups[0].model.to_string(),
            "-accel".into(),
            format!("{},thread={}", self.accelerator, self.tcg_thread),
            "-smp".into(),
            smp,
            "-m".into(),
            format!("{mib}M"),
        ])
    }
}
