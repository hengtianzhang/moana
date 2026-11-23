use crate::board::Sealed;
use crate::{
    BoardId, BoardSpec, Build, Capability, CoreGroup, Cpu, Parameters, Qemu, QemuVirtCortexA53,
    Range, qemu,
};

/// 单核的 QEMU A53 板型，用于核验单核布局和单核路径。
#[derive(Debug)]
pub struct QemuVirtCortexA53Up;

impl Sealed for QemuVirtCortexA53Up {}

impl BoardSpec for QemuVirtCortexA53Up {
    const BUILD: Build = QemuVirtCortexA53::BUILD;
    const CORE_GROUPS: &[CoreGroup] = QemuVirtCortexA53::CORE_GROUPS;
    const CPUS: &'static [Cpu] = &qemu::cpus::<1>(2);
    const ENABLE: &'static [Capability] = QemuVirtCortexA53::ENABLE;
    const ID: BoardId = BoardId::QemuVirtCortexA53Up;
    const KERNEL_LOAD_ADDRESS: Option<u64> = QemuVirtCortexA53::KERNEL_LOAD_ADDRESS;
    const NAME: &'static str = "qemu-virt-cortex-a53-up";
    const PARAMETERS: Parameters = QemuVirtCortexA53::PARAMETERS;
    const QEMU: Option<Qemu> = match QemuVirtCortexA53::QEMU {
        Some(qemu) => Some(Qemu { cpus: Range { default: 1, min: 1, max: 1, step: 1 }, ..qemu }),
        None => None,
    };
}
