use crate::board::Sealed;
use crate::{BoardId, BoardSpec, Build, Capability, CoreGroup, Cpu, Parameters, QemuVirtCortexA53};

/// 单核的 QEMU A53 板型，用于核验单核布局和单核路径。
#[derive(Debug)]
pub struct QemuVirtCortexA53Up;

impl Sealed for QemuVirtCortexA53Up {}

impl BoardSpec for QemuVirtCortexA53Up {
    const BUILD: Build = QemuVirtCortexA53::BUILD;
    const CORE_GROUPS: &[CoreGroup] = QemuVirtCortexA53::CORE_GROUPS;
    const CPUS: &'static [Cpu] = &Cpu::sequential::<1>();
    const ENABLE: &'static [Capability] = QemuVirtCortexA53::ENABLE;
    const ID: BoardId = BoardId::QemuVirtCortexA53Up;
    const NAME: &'static str = "qemu-virt-cortex-a53-up";
    const PARAMETERS: Parameters = QemuVirtCortexA53::PARAMETERS;
}
