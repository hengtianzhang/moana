//! 部署目标及其核心组配置。

use core::fmt;

use moa_boot::IrqchipConfig;

use crate::catalog::catalog;
use crate::{
    BuildConfig, Capability, Codegen, CoreParameters, Status, TargetParameters,
    capability_definition, targets,
};

/// 核心组的处理器型号。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CpuModel {
    /// Arm Cortex-A53。
    CortexA53,
    /// Arm Cortex-A72。
    CortexA72,
    /// Arm Cortex-A76。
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

/// 共用内核镜像、能力选择与代码生成策略的核心组。
///
/// 异构目标按核心类型分组。同一型号的修订版本、勘误或策略不同时，也可分组。
#[derive(Clone, Copy, Debug)]
pub struct CoreGroup {
    /// 该组的 CPU 型号。能力与编译策略由下列字段显式指定。
    pub model: CpuModel,
    /// 核心组参数。
    pub parameters: CoreParameters,
    /// 该组显式选择的 CPU 能力、勘误和缓解。
    pub enable: &'static [Capability],
    /// 该组内核镜像的代码生成策略。
    pub kernel_codegen: &'static [Codegen],
    /// 运行在该组上的用户程序的代码生成策略。
    pub user_codegen: &'static [Codegen],
}

/// 一个处理器及其配置组归属。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Cpu {
    /// `MPIDR_EL1` 的 Aff3、Aff2、Aff1、Aff0 位域，保留原始位位置。
    pub mpidr_affinity: u64,
    /// 对应 [`TargetSpec::core_groups`] 中的下标。
    pub core_group: usize,
}

impl Cpu {
    /// 为 affinity 等于索引的同构目标构造处理器表。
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

/// 部署目标的静态平台参数、能力选择与构建设置。
#[derive(Clone, Copy, Debug)]
pub struct TargetSpec {
    /// 目标的命令行名称。
    pub name: &'static str,
    /// 构建设置。
    pub build: BuildConfig,
    /// 所有核心组共用的平台参数。
    pub parameters: TargetParameters,
    /// 加载器与各核心组的内核共用的中断控制器布局。
    /// `GICv3` 重分发器下标与 [`Self::cpus`] 一致。
    pub irqchip: IrqchipConfig,
    /// EL1 虚拟定时器（`CNTV`）的 GIC PPI INTID。
    pub timer_intid: u16,
    /// 板型连接的 PMU 溢出中断，使用 GIC PPI 的 INTID。
    pub pmu_intid: u16,
    /// 平台级显式能力选择。
    pub enable: &'static [Capability],
    /// 核心配置组，每组对应一份内核镜像。
    pub core_groups: &'static [CoreGroup],
    /// 逐核记录 MPIDR affinity 和核心组下标。
    pub cpus: &'static [Cpu],
}

impl TargetSpec {
    /// 检查能力是否由部署目标、核心组或任一侧的 Rust 编译目标选中。
    pub fn has(self, core: CoreGroup, capability: Capability) -> bool {
        self.has_selected_capability(core, capability)
            || self.build.kernel.requires.contains(&capability)
            || self.build.user.requires.contains(&capability)
    }

    pub(crate) fn has_selected_capability(self, core: CoreGroup, capability: Capability) -> bool {
        self.enable.contains(&capability) || core.enable.contains(&capability)
    }

    /// 枚举已选择但未实现的能力，返回核心组下标和能力。
    ///
    /// 顺序依次为组定义和能力目录顺序。同一平台级能力可出现在多个组。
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

    /// 按完整 MPIDR affinity 查找处理器所属的配置组。
    pub fn core_group_for_mpidr(self, mpidr_affinity: u64) -> Option<CoreGroup> {
        let cpu = self.cpus.iter().find(|cpu| cpu.mpidr_affinity == mpidr_affinity)?;
        self.core_groups.get(cpu.core_group).copied()
    }
}

catalog! {
    /// 已登记的部署目标标识。
    pub enum TargetId;

    /// 取得该目标的静态配置。
    fn spec -> TargetSpec;

    /// 单核的 `Cortex`-`A53` / `GICv2`。
    QemuVirtCortexA53Up => targets::A53_UP,
    /// `Cortex`-`A53` / `GICv2`。
    QemuVirtCortexA53 => targets::A53,
    /// QEMU Cortex-A72，使用 `GICv3`。
    QemuVirtCortexA72 => targets::A72,
    /// QEMU Cortex-A76，使用 `GICv3`。
    QemuVirtCortexA76 => targets::A76,
    /// QEMU Cortex-A76 的基础能力配置。
    QemuVirtCortexA76NoCap => targets::A76_NOCAP,
    /// `Rockchip` `RK3399` 实体平台的六核配置。
    Rk3399 => targets::RK3399,
}

impl TargetId {
    /// 目录提供的默认值为 QEMU Cortex-A72。工具可选择自己的默认值。
    pub const DEFAULT: Self = Self::QemuVirtCortexA72;

    /// 目标的完整命令行名称。
    pub const fn name(self) -> &'static str {
        self.spec().name
    }

    /// 查询内置目标，不接受外部配置片段。
    pub fn find(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|id| id.name() == name)
    }
}
