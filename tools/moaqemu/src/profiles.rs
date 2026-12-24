//! Built-in target's QEMU `virt` run arguments.

use moa_sizes::Sizes;
use moatargets::TargetId;

use crate::{Qemu, QemuTopology, Range, Switch};

pub(super) const A53: Qemu = Qemu {
    target: TargetId::QemuVirtCortexA53.spec(),
    executable: "qemu-system-aarch64",
    minimum_version: "10.2.0",
    machine: "virt-10.2",
    accelerator: "tcg",
    tcg_thread: "multi",
    secure: Switch::Off,
    virtualization: Switch::Off,
    highmem: Switch::Off,
    its: Switch::Off,
    iommu: "none",
    cpus: Range { default: 2, min: 1, max: 8, step: 1 },
    memory_mib: Range {
        default: usize::SZ_512M / usize::SZ_1M,
        min: usize::SZ_256M / usize::SZ_1M,
        max: usize::SZ_2G / usize::SZ_1M,
        step: usize::SZ_256M / usize::SZ_1M,
    },
    topology: QemuTopology { sockets: 1, clusters_per_socket: 1, threads_per_core: 1 },
};

pub(super) const A53_UP: Qemu = Qemu {
    target: TargetId::QemuVirtCortexA53Up.spec(),
    cpus: Range { default: 1, min: 1, max: 1, step: 1 },
    ..A53
};

pub(super) const A72: Qemu = Qemu {
    target: TargetId::QemuVirtCortexA72.spec(),
    executable: "qemu-system-aarch64",
    minimum_version: "10.2.0",
    machine: "virt-10.2",
    accelerator: "tcg",
    tcg_thread: "multi",
    secure: Switch::Off,
    virtualization: Switch::On,
    highmem: Switch::On,
    its: Switch::Off,
    iommu: "none",
    cpus: Range { default: 4, min: 2, max: 8, step: 2 },
    memory_mib: Range {
        default: usize::SZ_2G / usize::SZ_1M,
        min: usize::SZ_512M / usize::SZ_1M,
        max: usize::SZ_8G / usize::SZ_1M,
        step: usize::SZ_512M / usize::SZ_1M,
    },
    topology: QemuTopology { sockets: 1, clusters_per_socket: 2, threads_per_core: 1 },
};

pub(super) const A76: Qemu = Qemu {
    target: TargetId::QemuVirtCortexA76.spec(),
    executable: "qemu-system-aarch64",
    minimum_version: "10.2.0",
    machine: "virt-10.2",
    accelerator: "tcg",
    tcg_thread: "multi",
    // QEMU starts an ELF from the highest exception level, with the loader entering from EL2.
    secure: Switch::Off,
    virtualization: Switch::On,
    highmem: Switch::On,
    its: Switch::Off,
    iommu: "none",
    cpus: Range { default: 8, min: 4, max: 16, step: 4 },
    memory_mib: Range {
        default: usize::SZ_4G / usize::SZ_1M,
        min: usize::SZ_1G / usize::SZ_1M,
        max: usize::SZ_16G / usize::SZ_1M,
        step: usize::SZ_1G / usize::SZ_1M,
    },
    topology: QemuTopology { sockets: 2, clusters_per_socket: 2, threads_per_core: 1 },
};

pub(super) const A76_NOCAP: Qemu = Qemu { target: TargetId::QemuVirtCortexA76NoCap.spec(), ..A76 };
