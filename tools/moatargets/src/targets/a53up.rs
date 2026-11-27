use super::a53::A53;
use crate::{Cpu, TargetSpec};

/// 单核的 `QEMU` `A53` 目标，用于验证单核布局和启动路径。
pub(crate) const A53_UP: TargetSpec =
    TargetSpec { name: "qemu-virt-cortex-a53-up", cpus: &Cpu::sequential::<1>(), ..A53 };
