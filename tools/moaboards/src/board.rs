//! 板型构建契约和宿主目录视图。

use crate::model::catalog;
use crate::{
    Build, Capability, CoreGroup, Parameters, Qemu, QemuVirtCortexA53, QemuVirtCortexA53Up,
    QemuVirtCortexA72, QemuVirtCortexA76,
};

mod sealed {
    pub trait Sealed {}
}

pub(crate) use sealed::Sealed;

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

    /// 核心组；每组对应一份内核镜像，各组核心数之和为板型核心数。
    const CORES: &'static [CoreGroup];

    /// 裸镜像物理加载地址。
    const KERNEL_LOAD_ADDRESS: u64;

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
    /// 核心组。
    pub cores: &'static [CoreGroup],
    /// 裸镜像物理加载地址。
    pub kernel_load_address: u64,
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
            cores: B::CORES,
            kernel_load_address: B::KERNEL_LOAD_ADDRESS,
            qemu: B::QEMU,
        }
    }

    /// 板型核心数，即各核心组核心数之和。
    pub fn cpus(self) -> usize {
        self.cores.iter().map(|core| core.cores).sum()
    }
}
