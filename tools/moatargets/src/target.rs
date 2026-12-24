//! Deployment target and its core group configuration.

use core::fmt;

use moa_boot::IrqchipConfig;

use crate::catalog::catalog;
use crate::{
    BuildConfig, Capability, CoreParameters, Status, TargetParameters, capability_definition,
    targets,
};

/// Processor model of the core group.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CpuModel {
    /// Arm Cortex-A53.
    CortexA53,
    /// Arm Cortex-A72.
    CortexA72,
    /// Arm Cortex-A76.
    CortexA76,
}

impl fmt::Display for CpuModel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::CortexA53 => "cortex-a53",
            Self::CortexA72 => "cortex-a72",
            Self::CortexA76 => "cortex-a76",
        })
    }
}

/// Core team responsible for shared kernel image, capability selection, and
/// code generation strategy.
///
/// Heterogeneous targets are grouped by core type. Targets of the same model with different
/// revisions, errata, or strategies are also grouped.
#[derive(Clone, Copy, Debug)]
pub struct CoreGroup {
    /// The CPU model of this group.
    pub model: CpuModel,
    /// Core group parameters.
    pub parameters: CoreParameters,
    /// This group explicitly selects CPU capabilities, errata, and mitigations. The compilation
    /// strategy is derived from the final capability set.
    pub enable: &'static [Capability],
}

/// A processor and its associated configuration group.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Cpu {
    /// The Aff3, Aff2, Aff1, and Aff0 bit fields in `MPIDR_EL1` retain
    /// their original bit positions.
    pub mpidr_affinity: u64,
    /// Corresponding index in [`TargetSpec::core_groups`].
    pub core_group: usize,
}

impl Cpu {
    /// Construct a processor table for homogeneous targets where affinity equals index.
    pub(crate) const fn sequential<const N: usize>() -> [Self; N] {
        let mut cpus = [Self { mpidr_affinity: 0, core_group: 0 }; N];
        let mut index = 0;
        while index < N {
            cpus[index].mpidr_affinity = index as u64;
            index += 1;
        }
        cpus
    }
}

/// Static platform parameters, capability selection, and build settings for the target deployment.
#[derive(Clone, Copy, Debug)]
pub struct TargetSpec {
    /// The command-line name of the target.
    pub name: &'static str,
    /// Build setup.
    pub build: BuildConfig,
    /// Platform parameters shared by all core groups.
    pub parameters: TargetParameters,
    /// Loader shares the interrupt controller layout with the kernel used by each core group.
    /// The `GICv3` redistributor index matches [`Self::cpus`].
    pub irqchip: IrqchipConfig,
    /// GIC PPI INTID for EL1 virtual timer (`CNTV`).
    pub timer_intid: u16,
    /// Overflow interrupt from PMU with board-type connection, using GIC PPI INTID.
    pub pmu_intid: u16,
    /// Platform-level explicit capability selection.
    pub enable: &'static [Capability],
    /// Core configuration group, each group corresponding to one kernel image.
    pub core_groups: &'static [CoreGroup],
    /// Track MPIDR affinity and core group index per core.
    pub cpus: &'static [Cpu],
}

impl TargetSpec {
    /// Check if the capability is selected by the deployment target, core group, or either side's
    /// Rust compilation target.
    pub fn has(self, core: CoreGroup, capability: Capability) -> bool {
        self.enable.contains(&capability)
            || core.enable.contains(&capability)
            || self.build.kernel.requires.contains(&capability)
            || self.build.user.requires.contains(&capability)
    }

    /// Enumerate selected but unimplemented capabilities, return the core
    /// group index and capability.
    ///
    /// Order follows group definition and capability catalog order. The same platform-level
    /// capability may appear in multiple groups.
    pub fn unimplemented_capabilities(self) -> impl Iterator<Item = (usize, Capability)> {
        self.core_groups.iter().copied().enumerate().flat_map(move |(index, core)| {
            Capability::ALL
                .iter()
                .copied()
                .filter(move |&capability| {
                    capability_definition(capability).status == Status::Unimplemented
                        && self.has(core, capability)
                })
                .map(move |capability| (index, capability))
        })
    }

    /// Look up the configuration group for a processor by complete MPIDR affinity.
    pub fn core_group_for_mpidr(self, mpidr_affinity: u64) -> Option<CoreGroup> {
        let cpu = self.cpus.iter().find(|cpu| cpu.mpidr_affinity == mpidr_affinity)?;
        self.core_groups.get(cpu.core_group).copied()
    }
}

catalog! {
    /// Identifier of registered deployment targets.
    pub enum TargetId;

    /// Retrieve the static configuration of this target.
    fn spec -> TargetSpec;

    /// Single-core `Cortex-A53` with `GICv2`.
    QemuVirtCortexA53Up => targets::A53_UP,
    /// `Cortex-A53` / `GICv2`.
    QemuVirtCortexA53 => targets::A53,
    /// QEMU Cortex-A72, using `GICv3`.
    QemuVirtCortexA72 => targets::A72,
    /// QEMU Cortex-A76, using `GICv3`.
    QemuVirtCortexA76 => targets::A76,
    /// Base capability configuration for QEMU Cortex-A76.
    QemuVirtCortexA76NoCap => targets::A76_NOCAP,
    /// Six-core configuration for the physical `Rockchip` `RK3399` platform.
    Rk3399 => targets::RK3399,
}

impl TargetId {
    /// The catalog defaults to QEMU Cortex-A72. Tools may choose their own defaults.
    pub const DEFAULT: Self = Self::QemuVirtCortexA72;

    /// The full command-line name of the target.
    pub const fn name(self) -> &'static str {
        self.spec().name
    }

    /// Query built-in target, no external configuration fragments accepted.
    pub fn find(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|id| id.name() == name)
    }
}
