//! 板型构建契约和宿主目录视图。

use crate::catalog::catalog;
use crate::{
    Build, Capability, Codegen, CoreParameters, Parameters, Qemu, QemuVirtCortexA53,
    QemuVirtCortexA53Up, QemuVirtCortexA72, QemuVirtCortexA76, Rk3588, Status,
};

mod sealed {
    pub trait Sealed {}
}

pub(crate) use sealed::Sealed;

/// 一组同类核心：共用一份内核镜像、一组能力选择和一套代码生成策略。
///
/// 异构板型按核心类型分为多个核心组；同一型号若修订版本、勘误或策略不同，也应分组。
#[derive(Clone, Copy, Debug)]
pub struct CoreGroup {
    /// 核心型号，例如 `cortex-a53`；`QEMU` 板型以此作为 `-cpu`。
    pub model: &'static str,
    /// 核心组参数。
    pub parameters: CoreParameters,
    /// 核心级的显式选择：`CPU` 能力、`CPU` 勘误和缓解。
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
    /// 对应板型 `CORE_GROUPS` 中的下标。
    pub core_group: usize,
}

/// 板型的唯一配置定义；生成工程据此为运行库写出配置 trait 的实现。
pub trait BoardSpec: Sealed {
    /// 板型名称。
    const NAME: &'static str;

    /// 宿主目录身份。
    const ID: BoardId;

    /// 编译与链接设置。
    const BUILD: Build;

    /// 平台参数，全板共用。
    const PARAMETERS: Parameters;

    /// 平台级的显式选择，例如中断控制器和平台勘误，对全部核心组生效。
    const ENABLE: &'static [Capability];

    /// 核心配置组，每组对应一份内核镜像。
    const CORE_GROUPS: &'static [CoreGroup];

    /// 逐核列出 MPIDR affinity 和配置组归属。
    const CPUS: &'static [Cpu];

    /// 板型固定的裸镜像物理加载地址；由启动工程选择时为 `None`。
    const KERNEL_LOAD_ADDRESS: Option<u64>;

    /// QEMU 运行环境及可调范围；实体板为 `None`。
    const QEMU: Option<Qemu>;
}

catalog! {
    /// 板型标识，全部登记板型；是否可构建需另调用 `build_plan`。
    pub enum BoardId;

    /// 取得 `trait` 定义对应的目录视图。
    fn info -> BoardInfo;

    /// 单核的 `Cortex`-`A53` / `GICv2`。
    QemuVirtCortexA53Up => BoardInfo::of::<QemuVirtCortexA53Up>(),
    /// `Cortex`-`A53` / `GICv2`。
    QemuVirtCortexA53 => BoardInfo::of::<QemuVirtCortexA53>(),
    /// `Cortex`-`A72` / `GICv3` 草案。
    QemuVirtCortexA72 => BoardInfo::of::<QemuVirtCortexA72>(),
    /// `Cortex`-`A76` / `GICv3` 草案。
    QemuVirtCortexA76 => BoardInfo::of::<QemuVirtCortexA76>(),
    /// `Rockchip` `RK3588` 实体平台的多核配置。
    Rk3588 => BoardInfo::of::<Rk3588>(),
}

impl BoardId {
    /// 工具默认板型；未指定运行参数时使用该板型自己的默认值。
    pub const DEFAULT: Self = Self::QemuVirtCortexA72;

    /// 稳定的命令行名称。
    pub const fn name(self) -> &'static str {
        self.info().name
    }

    /// 查询内置板型，不接受外部配置片段。
    pub fn find(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|id| id.name() == name)
    }
}

/// 不需要泛型时使用的只读目录视图；由 `trait` 关联常量构造。
#[derive(Clone, Copy, Debug)]
pub struct BoardInfo {
    /// 板型标识。
    pub id: BoardId,
    /// 板型定义的名称。
    pub name: &'static str,
    /// 构建设置。
    pub build: Build,
    /// 平台参数。
    pub parameters: Parameters,
    /// 平台级显式能力选择。
    pub enable: &'static [Capability],
    /// 核心配置组。
    pub core_groups: &'static [CoreGroup],
    /// 逐核配置归属表。
    pub cpus: &'static [Cpu],
    /// 裸镜像物理加载地址。
    pub kernel_load_address: Option<u64>,
    /// `QEMU` 配置；实体板为 `None`。
    pub qemu: Option<Qemu>,
}

impl BoardInfo {
    /// 从板型 `trait` 获取相同配置；不需要实例化板型。
    pub const fn of<B: BoardSpec>() -> Self {
        Self {
            id: B::ID,
            name: B::NAME,
            build: B::BUILD,
            parameters: B::PARAMETERS,
            enable: B::ENABLE,
            core_groups: B::CORE_GROUPS,
            cpus: B::CPUS,
            kernel_load_address: B::KERNEL_LOAD_ADDRESS,
            qemu: B::QEMU,
        }
    }

    /// 查询核心组 `core` 的最终能力集合：板级选择、该组选择及两侧目标的强制要求之并。
    pub fn has(self, core: CoreGroup, capability: Capability) -> bool {
        self.has_kernel_capability(core, capability)
            || self.build.user.requires.contains(&capability)
    }

    pub(crate) fn has_kernel_capability(self, core: CoreGroup, capability: Capability) -> bool {
        self.enable.contains(&capability)
            || core.enable.contains(&capability)
            || self.build.kernel.requires.contains(&capability)
    }

    /// 枚举已选择但未实现的能力，返回核心组下标和能力。
    ///
    /// 顺序依次为组定义和能力目录顺序。同一板级能力可出现在多个组。
    pub fn unimplemented_capabilities(self) -> impl Iterator<Item = (usize, Capability)> {
        self.core_groups.iter().copied().enumerate().flat_map(move |(index, core)| {
            Capability::ALL
                .iter()
                .copied()
                .filter(move |&capability| {
                    capability.definition().status == Status::Unimplemented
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
