use super::a53::A53;
use crate::{Cpu, TargetSpec};

/// QEMU virt 的单核 Cortex-A53 配置。
pub(crate) const A53_UP: TargetSpec =
    TargetSpec { name: "qemu-virt-cortex-a53-up", cpus: &Cpu::sequential::<1>(), ..A53 };
