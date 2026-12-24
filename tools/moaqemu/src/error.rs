//! Error in validation of `QEMU` configuration and runtime parameters.

use core::{error, fmt};

use moatargets::ConfigError;

/// Reasons why `QEMU` configuration or runtime parameters cannot be accepted.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QemuError {
    /// The target configuration is invalid.
    Target(ConfigError),
    /// `virt` supports only one core group.
    CoreGroups,
    /// Number of CPUs, range, or topology does not meet `virt` constraints.
    CpuRange,
    /// Invalid memory parameter format or target memory range.
    MemoryRange,
    /// Number of CPU cores exceeds configured range.
    RuntimeCpus(usize),
    /// Runtime memory exceeds configured range, unit MiB.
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
