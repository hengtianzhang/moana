//! Target runtime configuration, topology, and parameter validation.

use moaqemu::{Qemu, QemuError, Range, Switch};
use moatargets::{ConfigError, TargetId};

#[test]
fn profiles_match_the_registered_targets() {
    for (id, cpu_model, cpus, memory) in [
        (TargetId::QemuVirtCortexA53Up, "cortex-a53", 1, 512),
        (TargetId::QemuVirtCortexA53, "cortex-a53", 2, 512),
        (TargetId::QemuVirtCortexA72, "cortex-a72", 4, 2048),
        (TargetId::QemuVirtCortexA76, "cortex-a76", 8, 4096),
        (TargetId::QemuVirtCortexA76NoCap, "cortex-a76", 8, 4096),
    ] {
        let qemu = Qemu::for_target(id).unwrap();
        assert_eq!(qemu.target.name, id.name());
        assert_eq!(qemu.target.cpus, id.spec().cpus);
        assert_eq!((qemu.cpus.default, qemu.memory_mib.default), (cpus, memory));
        let args = qemu.args(cpus, &memory.to_string()).unwrap();
        assert!(args.windows(2).any(|pair| pair == ["-cpu", cpu_model]));
        assert!(args.windows(2).any(|pair| pair[0] == "-M" && pair[1].contains(",secure=off,")));
    }
    assert!(Qemu::for_target(TargetId::Rk3399).is_none());
    assert_eq!(Qemu::KERNEL_LOAD_ADDRESS, 0x4008_0000);
}

#[test]
fn cpu_range_and_topology_must_fit_the_target() {
    let mut qemu = Qemu::for_target(TargetId::QemuVirtCortexA76).unwrap();
    qemu.cpus.max = 20;
    assert_eq!(qemu.validate(), Err(QemuError::CpuRange));

    let mut qemu = Qemu::for_target(TargetId::QemuVirtCortexA72).unwrap();
    qemu.topology.clusters_per_socket = 3;
    assert_eq!(qemu.validate(), Err(QemuError::CpuRange));
}

#[test]
fn virt_requires_a_valid_target_with_one_core_group() {
    let mut qemu = Qemu::for_target(TargetId::QemuVirtCortexA72).unwrap();
    qemu.target = TargetId::Rk3399.spec();
    assert_eq!(qemu.validate(), Err(QemuError::CoreGroups));

    qemu.target.cpus = &[];
    assert_eq!(qemu.validate(), Err(QemuError::Target(ConfigError::Cores)));
}

#[test]
fn runtime_ranges_enforce_topology_and_limits() {
    for qemu in TargetId::ALL.iter().copied().filter_map(Qemu::for_target) {
        let cpus = qemu.cpus;
        let memory = qemu.memory_mib;
        qemu.validate_run(cpus.min, memory.min).unwrap();
        qemu.validate_run(cpus.max, memory.max).unwrap();
        qemu.validate_run(cpus.default, memory.default).unwrap();
        assert_eq!(qemu.validate_run(0, memory.default), Err(QemuError::RuntimeCpus(0)));
        assert!(qemu.validate_run(cpus.max + 1, memory.default).is_err());
        assert!(qemu.validate_run(cpus.default, memory.max + 1).is_err());
    }
    let qemu = Qemu::for_target(TargetId::QemuVirtCortexA76).unwrap();
    assert_eq!(qemu.validate_run(6, 4096), Err(QemuError::RuntimeCpus(6)));
    assert_eq!(qemu.validate_run(8, 1536), Err(QemuError::RuntimeMemory(1536)));
}

#[test]
fn memory_range_overflow_is_rejected() {
    let mut qemu = Qemu::for_target(TargetId::QemuVirtCortexA76).unwrap();
    qemu.memory_mib = Range { default: 1, min: 1, max: usize::MAX, step: 1 };
    assert_eq!(qemu.validate(), Err(QemuError::MemoryRange));
}

#[test]
fn arguments_validate_memory_and_cpu_topology() {
    for qemu in TargetId::ALL.iter().copied().filter_map(Qemu::for_target) {
        let args = qemu.args(qemu.cpus.default, &format!("{}M", qemu.memory_mib.default)).unwrap();
        assert!(args.iter().any(|a| a.contains(&format!("maxcpus={}", qemu.cpus.default))));
        assert!(qemu.args(qemu.target.cpus.len() + 1, "2G").is_err());
        assert!(qemu.args(qemu.cpus.default, "18446744073709551615T").is_err());
    }
}

#[test]
fn cpu_topology_uses_the_selected_cpu_count() {
    let qemu = Qemu::for_target(TargetId::QemuVirtCortexA76).unwrap();
    let members = |cpus| {
        qemu.cpu_topology(cpus)
            .unwrap()
            .map(|(socket, cluster, cpu)| (socket, cluster, cpu.mpidr_affinity))
            .collect::<Vec<_>>()
    };
    assert_eq!(members(4), [(0, 0, 0), (0, 1, 1), (1, 0, 2), (1, 1, 3)]);
    assert_eq!(members(8), [
        (0, 0, 0),
        (0, 0, 1),
        (0, 1, 2),
        (0, 1, 3),
        (1, 0, 4),
        (1, 0, 5),
        (1, 1, 6),
        (1, 1, 7)
    ]);
    assert_eq!(members(16).len(), qemu.target.cpus.len());
    assert_eq!(qemu.cpu_topology(6).err(), Some(QemuError::RuntimeCpus(6)));
}

#[test]
fn memory_without_a_suffix_uses_mib() {
    let qemu = Qemu::for_target(TargetId::QemuVirtCortexA72).unwrap();
    let expected = qemu.args(4, "2048M").unwrap();
    for memory in ["2048", "2048m", "2G", "2g", "2097152K", "2097152k"] {
        assert_eq!(qemu.args(4, memory).unwrap(), expected, "{memory}");
    }
    assert!(expected.windows(2).any(|pair| pair == ["-m", "2048M"]));
    for mib in [0, 2049, 8704] {
        assert_eq!(qemu.args(4, &mib.to_string()), Err(QemuError::RuntimeMemory(mib)));
    }
}

#[test]
fn memory_rejects_invalid_units_alignment_and_overflow() {
    let qemu = Qemu::for_target(TargetId::QemuVirtCortexA72).unwrap();
    for memory in
        ["", "M", "+2048", "2048B", "1K", "18446744073709551615T", "18446744073709551615t"]
    {
        assert_eq!(qemu.args(4, memory), Err(QemuError::MemoryRange), "{memory}");
    }
}

#[test]
fn virt_ram_range_accounts_for_ram_base() {
    let mut qemu = Qemu::for_target(TargetId::QemuVirtCortexA72).unwrap();
    qemu.highmem = Switch::Off;
    qemu.memory_mib = Range { default: 3072, min: 3072, max: 3072, step: 1 };
    qemu.validate().unwrap();
    qemu.memory_mib = Range { default: 3073, min: 3073, max: 3073, step: 1 };
    assert_eq!(qemu.validate(), Err(QemuError::MemoryRange));
}
