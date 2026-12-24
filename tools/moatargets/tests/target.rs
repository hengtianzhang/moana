//! Deployment target catalog, core groups, and dependency constraints.

use std::collections::BTreeSet;

use moa_boot::PsciConduit;
use moa_cpucap::CpuCap;
use moatargets::{
    Capability, Codegen, ConfigError, ConstValue, CoreGroup, CoreParameters, Cpu, CpuModel,
    Parameter, Scope, Status, TargetId, TargetSpec, TranslationMode, capability_definition,
};
use toml::Value;

/// Core group for A72 target, for constructing test targets.
const A72: CoreGroup = TargetId::QemuVirtCortexA72.spec().core_groups[0];

/// Two core groups: the first group is identical to A72, the second group enables
/// CRC and atomic instructions.
const TWO_GROUPS: &[CoreGroup] = &[A72, CoreGroup {
    model: CpuModel::CortexA76,
    enable: &[Capability::Crc32, Capability::Atomics],
    ..A72
}];

const MIXED_CPUS: &[Cpu] =
    &[Cpu { mpidr_affinity: 0, core_group: 0 }, Cpu { mpidr_affinity: 1, core_group: 1 }, Cpu {
        mpidr_affinity: 0x100,
        core_group: 1,
    }];

/// Heterogeneous test target with two core groups.
const fn heterogeneous() -> TargetSpec {
    TargetSpec { core_groups: TWO_GROUPS, cpus: MIXED_CPUS, ..TargetId::QemuVirtCortexA72.spec() }
}

#[test]
fn registered_targets_resolve_by_name() {
    for id in TargetId::ALL.iter().copied() {
        assert_eq!(TargetId::find(id.spec().name), Some(id));
    }
    assert!(TargetId::find("rk3588").is_none());
    assert!(TargetId::find("unknown").is_none());
}

#[test]
fn cpu_cap_expression_uses_none_for_disabled_fields() {
    let defaults = ConstValue::CpuCap(Box::new(CpuCap::NONE));
    assert_eq!(defaults.to_string(), "CpuCap::NONE");

    let value =
        ConstValue::CpuCap(Box::new(CpuCap { has_fp: true, has_gicv3: true, ..CpuCap::NONE }));
    assert_eq!(
        value.to_string(),
        "CpuCap {\n        has_fp: true,\n        has_gicv3: true,\n        ..CpuCap::NONE\n    }"
    );
}

#[test]
fn qemu_targets_have_expected_cache_settings() {
    for id in [
        TargetId::QemuVirtCortexA53,
        TargetId::QemuVirtCortexA53Up,
        TargetId::QemuVirtCortexA72,
        TargetId::QemuVirtCortexA76,
        TargetId::QemuVirtCortexA76NoCap,
    ] {
        let target = id.spec();
        target.validate().unwrap();
        assert_eq!(target.parameters.va_bits, 48);
        assert_eq!(target.parameters.dma_cache_alignment_bytes, None, "{}", target.name);
        for &core in target.core_groups {
            assert!(target.has(core, Capability::CacheGeometry));
            assert_eq!(core.parameters.icache_line_bytes, 64);
            assert_eq!(core.parameters.dcache_line_bytes, 64);
            assert_eq!(core.parameters.icache_pipt, core.model != CpuModel::CortexA53);
            assert_eq!(core.parameters.icache_maintenance_step_bytes, 64);
            assert_eq!(core.parameters.dcache_maintenance_step_bytes, 64);
            assert_eq!(
                target.has(core, Capability::CacheIdc),
                id == TargetId::QemuVirtCortexA76,
                "{}",
                target.name
            );
            assert!(!target.has(core, Capability::CacheDic), "{}", target.name);
        }
    }
}

#[test]
fn a76_nocap_builds_with_only_baseline_capabilities() {
    let target = TargetId::QemuVirtCortexA76NoCap.spec();
    let plan = target.build_plan().unwrap();
    let core = plan.core_groups().next().unwrap();
    let enabled: Vec<_> = Capability::ALL.iter().copied().filter(|&cap| core.has(cap)).collect();
    assert_eq!(enabled, [
        Capability::Fp,
        Capability::Asimd,
        Capability::Gicv3,
        Capability::CacheGeometry
    ]);
    for scope in [Scope::Kernel, Scope::User] {
        assert!(core.rustflags(scope).iter().all(|flag| !flag.starts_with("-Ctarget-feature=")));
    }
}

#[test]
fn qemu_targets_build_with_their_selected_capabilities() {
    for id in [
        TargetId::QemuVirtCortexA53,
        TargetId::QemuVirtCortexA53Up,
        TargetId::QemuVirtCortexA72,
        TargetId::QemuVirtCortexA76,
    ] {
        let target = id.spec();
        let [core] = target.core_groups else { panic!("expected one core group") };
        for capability in [
            Capability::Evtstrm,
            Capability::Aes,
            Capability::Pmull,
            Capability::Sha1,
            Capability::Sha2,
            Capability::Pmuv3,
        ] {
            assert!(target.has(*core, capability), "{}: {capability:?}", target.name);
        }
        for capability in [
            Capability::Fphp,
            Capability::Asimdhp,
            Capability::Asimddp,
            Capability::Lrcpc,
            Capability::Dcpop,
            Capability::Pan,
            Capability::HwAf,
            Capability::HwDbm,
        ] {
            assert_eq!(target.has(*core, capability), core.model == CpuModel::CortexA76);
        }
        for capability in [Capability::GicPrioMasking, Capability::GicRelaxedSync] {
            assert_eq!(target.has(*core, capability), target.irqchip.version() == 3);
        }
        target.build_plan().unwrap();
    }
}

#[test]
fn a53_and_a72_derive_target_features_for_each_scope() {
    for id in
        [TargetId::QemuVirtCortexA53Up, TargetId::QemuVirtCortexA53, TargetId::QemuVirtCortexA72]
    {
        let target = id.spec();
        let core = target.build_plan().unwrap().core_groups().next().unwrap();
        for (scope, features) in [(Scope::Kernel, "+crc,+pmuv3"), (Scope::User, "+aes,+crc,+sha2")]
        {
            let mut flags = core
                .rustflags(scope)
                .iter()
                .filter_map(|flag| flag.strip_prefix("-Ctarget-feature="));
            assert_eq!(flags.next(), Some(features), "{} {scope:?}", target.name);
            assert_eq!(flags.next(), None, "{} {scope:?}", target.name);
        }
    }
}

#[test]
fn rk3399_builds_both_hardware_groups_and_the_shared_loader() {
    let id = TargetId::find("rk3399").unwrap();
    assert_eq!(id, TargetId::Rk3399);
    let target = id.spec();
    target.validate().unwrap();
    assert_eq!(target.parameters.counter_frequency_hz, 24_000_000);
    assert_eq!(target.parameters.psci_conduit, PsciConduit::Smc);
    assert_eq!(target.parameters.dma_cache_alignment_bytes, Some(128));
    assert_eq!(target.timer_intid, 27);
    assert_eq!(target.pmu_intid, 23);

    assert_eq!(
        target.cpus.iter().map(|cpu| (cpu.mpidr_affinity, cpu.core_group)).collect::<Vec<_>>(),
        [(0, 0), (1, 0), (2, 0), (3, 0), (0x100, 1), (0x101, 1),]
    );
    let [a53, a72] = target.core_groups else { panic!("expected A53 and A72 core groups") };
    assert!(!a53.parameters.icache_pipt && a72.parameters.icache_pipt);
    assert_eq!((a53.model, a53.parameters.pa_bits), (CpuModel::CortexA53, 40));
    assert_eq!((a72.model, a72.parameters.pa_bits), (CpuModel::CortexA72, 44));
    for &core in target.core_groups {
        assert!(target.has(core, Capability::Crc32));
        assert!(target.has(core, Capability::Gicv3));
        assert!(!target.has(core, Capability::Atomics));
        assert_eq!(core.parameters.icache_maintenance_step_bytes, 64);
        assert_eq!(core.parameters.dcache_maintenance_step_bytes, 64);
    }

    assert_eq!(target.unimplemented_capabilities().next(), None);
    let plan = target.build_plan().unwrap();
    let user = plan.shared_user_plan().unwrap();
    assert!(user.rustflags.iter().any(|flag| flag == "-Ctarget-feature=+aes,+crc,+sha2"));
    assert!(user.rustflags.iter().all(|flag| flag != "--cfg=moa_harden_sls"));
    assert!(user.rustflags.iter().any(|flag| flag == "-Clink-arg=--fix-cortex-a53-843419"));
    assert!(user.target_spec_features.contains(&"+fix-cortex-a53-835769"));
    for (index, core) in plan.core_groups().enumerate() {
        let big = index == 1;
        for capability in [
            Capability::Evtstrm,
            Capability::GicPrioMasking,
            Capability::GicRelaxedSync,
            Capability::ErratumRk3399Gic,
            Capability::MitigationV1,
            Capability::MitigationSls,
        ] {
            assert!(core.has(capability));
        }
        for capability in [
            Capability::MitigationV2,
            Capability::MitigationV3a,
            Capability::MitigationV4,
            Capability::MitigationBhb,
        ] {
            assert_eq!(core.has(capability), big);
        }
        assert_eq!(core.has(Capability::Erratum843419), !big);
        assert_eq!(core.has(Capability::ErratumA53835769), !big);
        assert!(core.rustflags(Scope::Kernel).iter().any(|flag| flag == "--cfg=moa_harden_v1"));
        assert!(core.rustflags(Scope::Kernel).iter().any(|flag| flag == "--cfg=moa_harden_sls"));
        let constants = core.constants(Scope::Kernel);
        let ConstValue::CpuCap(cap) =
            &constants.iter().find(|item| item.name == "CPU_CAP").unwrap().value
        else {
            panic!("expected CPU_CAP");
        };
        assert_eq!(
            (cap.has_mitigation_v2, cap.has_mitigation_v4, cap.has_mitigation_bhb),
            (big, big, big)
        );
    }
    let cpus: Vec<_> = target.cpus.iter().map(|cpu| cpu.mpidr_affinity).collect();
    let loader = target.loader_plan(&cpus).unwrap();
    assert!(loader.capabilities().contains(&Capability::ErratumA53835769));
    assert!(loader.capabilities().contains(&Capability::MitigationBhb));
    assert!(loader.capabilities().contains(&Capability::Crc32));
    assert!(loader.target_spec_features().contains(&"+fix-cortex-a53-835769"));
    assert!(loader.rustflags().iter().all(|flag| flag != "--cfg=moa_harden_sls"));
}

#[test]
fn local_interrupts_require_distinct_gic_ppis() {
    for id in [TargetId::QemuVirtCortexA53, TargetId::QemuVirtCortexA76NoCap] {
        let target = id.spec();
        for intid in [15, 32] {
            let invalid_timer = TargetSpec { timer_intid: intid, ..target };
            assert_eq!(invalid_timer.validate(), Err(ConfigError::InvalidTimerInterrupt));
        }
        for intid in [15, 32, target.timer_intid] {
            let invalid_pmu = TargetSpec { pmu_intid: intid, ..target };
            assert_eq!(invalid_pmu.validate(), Err(ConfigError::InvalidPmuInterrupt));
        }
    }
}

#[test]
fn core_groups_must_be_present_and_non_empty() {
    let mut info = heterogeneous();
    info.core_groups = &[];
    assert_eq!(info.validate(), Err(ConfigError::Cores));
    info.core_groups = TWO_GROUPS;
    info.cpus = TargetId::QemuVirtCortexA72.spec().cpus;
    assert_eq!(info.validate(), Err(ConfigError::Cores));
}

#[test]
fn rejects_invalid_cpu_assignments() {
    const CPU: Cpu = Cpu { mpidr_affinity: 0, core_group: 0 };
    const CASES: &[(&[Cpu], ConfigError)] = &[
        (&[], ConfigError::Cores),
        (&[CPU, CPU], ConfigError::DuplicateMpidr(0)),
        (&[Cpu { core_group: 2, ..CPU }], ConfigError::InvalidCoreGroup(2)),
        (&[Cpu { mpidr_affinity: 1 << 31, ..CPU }], ConfigError::InvalidMpidr(1 << 31)),
    ];
    for &(cpus, error) in CASES {
        let info = TargetSpec { cpus, ..heterogeneous() };
        assert_eq!(info.validate(), Err(error));
    }
}

#[test]
fn mpidr_lookup_uses_full_affinity_to_select_core_group() {
    const RK3399: TargetSpec = TargetId::Rk3399.spec();
    const RK_A72: CoreGroup = RK3399.core_groups[1];
    const CORE_GROUPS: &[CoreGroup] = &[RK_A72, CoreGroup {
        parameters: CoreParameters { asid_bits: 8, ..RK_A72.parameters },
        ..RK_A72
    }];
    const CPUS: &[Cpu] = &[Cpu { mpidr_affinity: 0x400, core_group: 0 }, Cpu {
        mpidr_affinity: (1 << 32) | 0x400,
        core_group: 1,
    }];
    let target = TargetSpec { core_groups: CORE_GROUPS, cpus: CPUS, ..RK3399 };
    target.validate().unwrap();
    for (&cpu, asid_bits) in CPUS.iter().zip([16, 8]) {
        let group = target.core_group_for_mpidr(cpu.mpidr_affinity).unwrap();
        assert_eq!(group.parameters.asid_bits, asid_bits);
    }
    assert!(target.core_group_for_mpidr(0x500).is_none());
}

#[test]
fn heterogeneous_target_accepts_valid_cpu_assignments() {
    let info = heterogeneous();
    info.validate().unwrap();
    assert_eq!(info.cpus.len(), 3);
    assert_eq!(info.cpus.iter().map(|cpu| cpu.core_group).collect::<Vec<_>>(), [0, 1, 1]);
}

#[test]
fn core_group_selections_do_not_leak_between_groups() {
    let info = heterogeneous();
    let [first, second] = TWO_GROUPS else { unreachable!() };
    // Platform-level selections apply to both groups, while core-level selections apply
    // only to the current group.
    assert!(info.has(*first, Capability::Gicv3));
    assert!(info.has(*second, Capability::Gicv3));
    assert!(!info.has(*first, Capability::Atomics));
    assert!(info.has(*second, Capability::Atomics));
    let user = info.build_plan().unwrap().shared_user_plan().unwrap();
    assert!(user.rustflags.iter().any(|flag| flag == "-Ctarget-feature=+crc"));
}

#[test]
fn dma_alignment_must_fit_supported_page_granularity() {
    let mut info = TargetId::QemuVirtCortexA72.spec();
    for alignment in [None, Some(4), Some(64), Some(128), Some(4096)] {
        info.parameters.dma_cache_alignment_bytes = alignment;
        info.validate().unwrap();
    }
    for alignment in [0, 2, 96, 8192, 1 << 31] {
        info.parameters.dma_cache_alignment_bytes = Some(alignment);
        assert_eq!(info.validate(), Err(ConfigError::Parameter(Parameter::DmaCacheAlignmentBytes)));
    }
}

#[test]
fn rejects_invalid_numeric_and_joint_translation_parameters() {
    const NARROW_ASID: &[CoreGroup] =
        &[CoreGroup { parameters: CoreParameters { asid_bits: 12, ..A72.parameters }, ..A72 }];
    const WIDE_PA: &[CoreGroup] =
        &[CoreGroup { parameters: CoreParameters { pa_bits: 52, ..A72.parameters }, ..A72 }];
    let original = TargetId::QemuVirtCortexA72.spec();
    let mut info = original;
    info.core_groups = NARROW_ASID;
    assert_eq!(info.validate(), Err(ConfigError::Parameter(Parameter::AsidBits)));
    info = original;
    info.core_groups = WIDE_PA;
    assert_eq!(info.validate(), Err(ConfigError::Translation));
    info = original;
    info.parameters.translation_mode = TranslationMode::Lpa;
    assert_eq!(info.validate(), Err(ConfigError::Translation));
}

#[test]
fn rejects_capability_dependencies_conflicts_and_missing_parameters() {
    const SVE: &[CoreGroup] = &[CoreGroup { enable: &[Capability::Sve], ..A72 }];
    const CONFLICT: &[CoreGroup] = &[CoreGroup {
        enable: &[Capability::ErratumAmpereErratumAc03Cpu38, Capability::HwAf],
        ..A72
    }];
    let original = TargetId::QemuVirtCortexA53.spec();
    let mut info = original;
    info.core_groups = SVE;
    assert!(info.validate().is_err());
    info = original;
    info.core_groups = CONFLICT;
    assert!(matches!(info.validate(), Err(ConfigError::Conflict(_, _))));
}

#[test]
fn catalog_has_unique_ids_and_no_dependency_cycles() {
    fn visit(cap: Capability, path: &mut Vec<Capability>) {
        assert!(!path.contains(&cap), "capability dependency cycle: {path:?} -> {cap:?}");
        path.push(cap);
        for &dep in capability_definition(cap).requires {
            visit(dep, path);
        }
        path.pop();
    }
    let mut ids = BTreeSet::new();
    for &capability in Capability::ALL {
        let definition = capability_definition(capability);
        assert!(ids.insert(definition.id));
        assert_eq!(
            definition.status == Status::Implemented,
            matches!(
                capability,
                Capability::Fp
                    | Capability::Asimd
                    | Capability::Evtstrm
                    | Capability::Aes
                    | Capability::Pmull
                    | Capability::Pmuv3
                    | Capability::Sha1
                    | Capability::Sha2
                    | Capability::Crc32
                    | Capability::Atomics
                    | Capability::Fphp
                    | Capability::Asimdhp
                    | Capability::Asimdrdm
                    | Capability::Lrcpc
                    | Capability::Dcpop
                    | Capability::Asimddp
                    | Capability::Gicv3
                    | Capability::GicPrioMasking
                    | Capability::GicRelaxedSync
                    | Capability::CacheDic
                    | Capability::CacheIdc
                    | Capability::Cnp
                    | Capability::Pan
                    | Capability::Ras
                    | Capability::HwDbm
                    | Capability::HwAf
                    | Capability::Erratum843419
                    | Capability::ErratumA53835769
                    | Capability::ErratumRk3399Gic
                    | Capability::MitigationV1
                    | Capability::MitigationV2
                    | Capability::MitigationV3a
                    | Capability::MitigationV4
                    | Capability::MitigationBhb
                    | Capability::MitigationSls
                    | Capability::TlbRange
                    | Capability::CacheGeometry
            )
        );
        visit(capability, &mut Vec::new());
    }
    assert_eq!(Capability::ALL.len(), 210);
    assert_eq!(Codegen::ALL.len(), 35);
    assert_eq!(Parameter::ALL.len(), 15);
}

#[test]
fn runtime_manifests_only_depend_on_runtime_interfaces() {
    let kernel: Value = toml::from_str(include_str!("../../../moana/Cargo.toml")).unwrap();
    let user: Value = toml::from_str(include_str!("../../../moana_std/Cargo.toml")).unwrap();
    for manifest in [&kernel, &user] {
        // Only the configuration trait supplies these settings. The runtime declares no target
        // features and has no dependency on the target catalog.
        assert!(manifest.get("features").is_none());
        let deps = manifest.get("dependencies").and_then(Value::as_table);
        for forbidden in ["moatargets", "moa_board", "moa_cpumask"] {
            assert!(!deps.is_some_and(|deps| deps.contains_key(forbidden)));
        }
    }
}
