//! `QEMU` 配置与运行参数的校验错误。

use core::{error, fmt};

use moatargets::ConfigError;

/// `QEMU` 配置或运行参数无法接受的原因。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QemuError {
    /// 目标配置本身无效。
    Target(ConfigError),
    /// `virt` 只支持一种核心组。
    CoreGroups,
    /// 目标 `CPU` 数量、范围或拓扑不符合 `virt` 约束。
    CpuRange,
    /// 内存参数格式或目标内存范围无效。
    MemoryRange,
    /// 运行 `CPU` 数超出配置范围。
    RuntimeCpus(usize),
    /// 运行内存超出配置范围，单位 `MiB`。
    RuntimeMemory(usize),
}

impl fmt::Display for QemuError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl error::Error for QemuError {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        match self {
            Self::Target(error) => Some(error),
            _ => None,
        }
    }
}
