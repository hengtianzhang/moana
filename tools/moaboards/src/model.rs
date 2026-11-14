//! 目录中可被校验的数据结构。

use crate::{Capability, Codegen, CoreParameters, Parameter};

/// 由一份“变体 => 定义”清单同时生成目录枚举、全部条目和取值方法，避免枚举和数据表漂移。
macro_rules! catalog {
    (
        $(#[$enum_doc:meta])* pub enum $catalog:ident;
        $(#[$fn_doc:meta])* fn $method:ident -> $def:ty;
        $( $(#[$doc:meta])* $name:ident => $definition:expr, )*
    ) => {
        $(#[$enum_doc])*
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub enum $catalog { $( $(#[$doc])* $name, )* }

        impl $catalog {
            /// 全部条目，由定义同时生成。
            pub const ALL: &[Self] = &[$(Self::$name,)*];

            $(#[$fn_doc])*
            pub const fn $method(self) -> $def {
                match self { $(Self::$name => $definition,)* }
            }
        }
    }
}

pub(crate) use catalog;

/// 配置作用侧。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Scope {
    /// 内核。
    Kernel,
    /// 用户态。
    User,
}

/// 实现状态，不代表硬件是否支持。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Status {
    /// 已完成实现及相应验证。
    Implemented,
    /// 尚未完成实现，不能进入可执行构建计划。
    Unimplemented,
}

/// 某一侧的实现和强制修复约束。
#[derive(Clone, Copy, Debug)]
pub struct Implementation {
    /// 对应 `moana` 或 `moana_std` 配置 trait 中的 `bool` 关联常量名；未实现条目尚不可启用。
    pub constant: Option<&'static str>,
    /// 必须满足的指令集开关，不能由后续参数覆盖。
    pub target_features: &'static [&'static str],
    /// 最终 `ELF` 必须应用的链接修复。
    pub linker_fixes: &'static [&'static str],
}

impl Implementation {
    /// 没有配置常量、指令集开关和链接修复的一侧。
    pub const NONE: Self = Self { constant: None, target_features: &[], linker_fixes: &[] };

    /// 只声明配置常量名的一侧。
    pub const fn constant(name: &'static str) -> Self {
        Self { constant: Some(name), ..Self::NONE }
    }
}

/// 配置常量的取值，类型与运行库配置 trait 中的声明一致。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConstValue {
    /// `bool`。
    Bool(bool),
    /// `u8`。
    U8(u8),
    /// `usize`。
    Usize(usize),
}

impl ConstValue {
    /// 对应的 Rust 类型名。
    pub const fn ty(self) -> &'static str {
        match self {
            Self::Bool(_) => "bool",
            Self::U8(_) => "u8",
            Self::Usize(_) => "usize",
        }
    }
}

/// 一个配置常量：生成工程据此写出 `impl Config` 中的 `const NAME: TYPE = VALUE;`。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ConstItem {
    /// 关联常量名。
    pub name: &'static str,
    /// 取值。
    pub value: ConstValue,
}

/// 能力、勘误或安全缓解的依赖信息。
#[derive(Clone, Copy, Debug)]
pub struct CapabilityDef {
    /// 稳定的目录标识。
    pub id: &'static str,
    /// 实现状态。
    pub status: Status,
    /// 用户态能力通告标识，不是硬件使能开关。
    pub hwcap: Option<&'static str>,
    /// 必须已选择的前提，不自动增加。
    pub requires: &'static [Capability],
    /// 不可同时选择的条目。
    pub conflicts: &'static [Capability],
    /// 必须提供的参数。
    pub parameters: &'static [Parameter],
    /// 参数契约尚未确定，必须拒绝构建。
    pub parameters_pending: bool,
    /// 内核责任。
    pub kernel: Implementation,
    /// 用户态责任。
    pub user: Implementation,
}

/// `LLVM` 有效指令集引出的附加能力约束。
#[derive(Clone, Copy, Debug)]
pub struct ConditionalRequirement {
    /// 生效条件，不带正负号。
    pub target_feature: &'static str,
    /// 条件满足时必须已选的能力。
    pub requires: &'static [Capability],
}

/// 一个编译策略的实际参数和前提。
#[derive(Clone, Copy, Debug)]
pub struct CodegenDef {
    /// 目录标识。
    pub id: &'static str,
    /// 可用作用侧。
    pub scopes: &'static [Scope],
    /// `rustc` 的 `target`-`feature` 参数。
    pub target_features: &'static [&'static str],
    /// 硬件及实现前提。
    pub requires: &'static [Capability],
    /// 与其他指令集组合后的附加前提。
    pub requires_if: &'static [ConditionalRequirement],
}

/// 参数的校验表示；实际 `Board` 使用有类型的字段。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ParameterValue {
    /// 非负整数。
    Number(u64),
    /// 枚举值。
    Text(&'static str),
}

/// 参数的单值约束；地址翻译等联合约束另行校验。
#[derive(Clone, Copy, Debug)]
pub struct ParameterRule {
    /// 参数名。
    pub name: &'static str,
    /// 使用该参数的作用侧。
    pub scopes: &'static [Scope],
    /// 使用该参数要求的能力。
    pub requires: &'static [Capability],
    /// 非空时，只允许这些值。
    pub allowed: &'static [ParameterValue],
    /// 数值下界。
    pub min: u64,
    /// 数值上界。
    pub max: u64,
    /// 数值步长。
    pub multiple: u64,
    /// 是否必须为二次幂。
    pub power_of_two: bool,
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

/// 固定拓扑；每簇核心数由运行 `CPU` 数除以三者乘积得到。
#[derive(Clone, Copy, Debug)]
pub struct Topology {
    /// 插槽数。
    pub sockets: usize,
    /// 每插槽簇数。
    pub clusters: usize,
    /// 每核心线程数。
    pub threads: usize,
}

/// `QEMU` 执行契约；不能从 `CPU` 型号自动推导能力选择。
///
/// `QEMU` `virt` 只能指定一种 `-cpu`，因此只适用于恰好一个核心组的板型，
/// `CPU` 型号取自该核心组的 [`CoreGroup::model`]。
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

/// 显式的配置开关。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Switch {
    /// 开启。
    On,
    /// 关闭。
    Off,
}

/// 一组同类核心：共用一份内核镜像、一组能力选择和一套代码生成策略。
///
/// 异构板型按核心类型分为多个核心组；同一型号若修订版本、勘误或策略不同，也应分组。
#[derive(Clone, Copy, Debug)]
pub struct CoreGroup {
    /// 核心型号，例如 `cortex-a53`；`QEMU` 板型以此作为 `-cpu`。
    pub model: &'static str,
    /// 该组核心数，描述硬件，不是内核容量。
    pub cores: usize,
    /// 核心组参数。
    pub parameters: CoreParameters,
    /// 核心级的显式选择：`CPU` 能力、`CPU` 勘误和缓解。
    pub enable: &'static [Capability],
    /// 该组内核镜像的代码生成策略。
    pub kernel_codegen: &'static [Codegen],
    /// 运行在该组上的用户程序的代码生成策略。
    pub user_codegen: &'static [Codegen],
}
