//! 板级关联常量、核心组和依赖约束。

use std::collections::BTreeSet;

use moa_boot::PsciConduit;
use moaboards::{
    BoardId, BoardInfo, BoardSpec, Capability, Codegen, ConfigError, CoreGroup, CoreParameters,
    Cpu, Parameter, QemuVirtCortexA53, QemuVirtCortexA53Up, QemuVirtCortexA72, QemuVirtCortexA76,
    Rk3399, Scope, Status, TranslationMode,
};
use toml::Value;

/// A72 板型的核心组，供构造测试板型使用。
const A72: CoreGroup = BoardId::QemuVirtCortexA72.info().core_groups[0];

/// 两个核心组：第一组与 A72 相同，第二组额外选择 `Atomics` 和 `Lse`。
const TWO_GROUPS: &[CoreGroup] = &[A72, CoreGroup {
    model: "cortex-a76",
    enable: &[Capability::Crc32, Capability::Atomics],
    kernel_codegen: &[Codegen::Crc, Codegen::Lse],
    user_codegen: &[Codegen::Crc, Codegen::Lse],
    ..A72
}];

const MIXED_CPUS: &[Cpu] =
    &[Cpu { mpidr_affinity: 0, core_group: 0 }, Cpu { mpidr_affinity: 1, core_group: 1 }, Cpu {
        mpidr_affinity: 0x100,
        core_group: 1,
    }];

/// 测试使用的两组异构板型。
const fn heterogeneous() -> BoardInfo {
    BoardInfo { core_groups: TWO_GROUPS, cpus: MIXED_CPUS, ..BoardId::QemuVirtCortexA72.info() }
}

#[test]
fn board_specs_are_the_single_parameter_source() {
    fn check<B: BoardSpec>() {
        let info = BoardInfo::of::<B>();
        assert_eq!(info.name, B::NAME);
        assert_eq!(info.cpus, B::CPUS);
        assert_eq!(info.parameters.va_bits, B::PARAMETERS.va_bits);
        assert_eq!(BoardId::find(info.name), Some(info.id));
    }
    check::<QemuVirtCortexA53>();
    check::<QemuVirtCortexA53Up>();
    check::<QemuVirtCortexA72>();
    check::<QemuVirtCortexA76>();
    check::<Rk3399>();
    assert!(BoardId::find("rk3588").is_none());
    assert!(BoardId::find("unknown").is_none());
}

#[test]
fn qemu_boards_have_expected_cache_settings() {
    for id in [
        BoardId::QemuVirtCortexA53,
        BoardId::QemuVirtCortexA53Up,
        BoardId::QemuVirtCortexA72,
        BoardId::QemuVirtCortexA76,
    ] {
        let board = id.info();
        board.validate().unwrap();
        assert_eq!(board.parameters.va_bits, 48);
        assert_eq!(board.parameters.dma_cache_alignment_bytes, None, "{}", board.name);
        for &core in board.core_groups {
            assert!(board.has(core, Capability::CacheGeometry));
            assert_eq!(core.parameters.icache_maintenance_step_bytes, 64);
            assert_eq!(core.parameters.dcache_maintenance_step_bytes, 64);
            assert_eq!(
                board.has(core, Capability::CacheIdc),
                id == BoardId::QemuVirtCortexA76,
                "{}",
                board.name
            );
            assert!(!board.has(core, Capability::CacheDic), "{}", board.name);
        }
        assert_eq!(
            id.build_plan().unwrap_err(),
            ConfigError::Unimplemented(Capability::CacheGeometry)
        );
    }
}

#[test]
fn rk3399_tracks_hardware_groups_and_reports_unimplemented_capabilities() {
    let id = BoardId::find("rk3399").unwrap();
    assert_eq!(id, BoardId::Rk3399);
    let board = id.info();
    board.validate().unwrap();
    assert_eq!(board.parameters.counter_frequency_hz, 24_000_000);
    assert_eq!(board.parameters.psci_conduit, PsciConduit::Smc);
    assert_eq!(board.parameters.dma_cache_alignment_bytes, Some(128));

    assert_eq!(
        board.cpus.iter().map(|cpu| (cpu.mpidr_affinity, cpu.core_group)).collect::<Vec<_>>(),
        [(0, 0), (1, 0), (2, 0), (3, 0), (0x100, 1), (0x101, 1),]
    );
    let [a53, a72] = board.core_groups else { panic!("expected A53 and A72 core groups") };
    assert_eq!((a53.model, a53.parameters.pa_bits), ("cortex-a53", 40));
    assert_eq!((a72.model, a72.parameters.pa_bits), ("cortex-a72", 44));
    for &core in board.core_groups {
        assert!(board.has(core, Capability::Crc32));
        assert!(board.has(core, Capability::Gicv3));
        assert!(!board.has(core, Capability::Atomics));
        assert_eq!(core.parameters.icache_maintenance_step_bytes, 64);
        assert_eq!(core.parameters.dcache_maintenance_step_bytes, 64);
    }

    let blockers: Vec<_> = board.unimplemented_capabilities().collect();
    assert_eq!(blockers.first(), Some(&(0, Capability::Evtstrm)));
    assert!(blockers.contains(&(0, Capability::Erratum843419)));
    assert!(!blockers.contains(&(1, Capability::Erratum843419)));
    for group in 0..2 {
        assert!(blockers.contains(&(group, Capability::ErratumRk3399Gic)));
    }
    assert_eq!(id.build_plan().unwrap_err(), ConfigError::Unimplemented(Capability::Evtstrm));
}

#[test]
fn core_groups_must_be_present_and_non_empty() {
    let mut info = heterogeneous();
    info.core_groups = &[];
    assert_eq!(info.validate(), Err(ConfigError::Cores));
    info.core_groups = TWO_GROUPS;
    info.cpus = BoardId::QemuVirtCortexA72.info().cpus;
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
        let info = BoardInfo { cpus, ..heterogeneous() };
        assert_eq!(info.validate(), Err(error));
    }
}

#[test]
fn mpidr_distinguishes_groups_with_the_same_cpu_model() {
    const RK3399: BoardInfo = BoardId::Rk3399.info();
    const RK_A72: CoreGroup = RK3399.core_groups[1];
    const CORE_GROUPS: &[CoreGroup] = &[RK_A72, CoreGroup {
        parameters: CoreParameters { asid_bits: 8, ..RK_A72.parameters },
        ..RK_A72
    }];
    const CPUS: &[Cpu] = &[Cpu { mpidr_affinity: 0x400, core_group: 0 }, Cpu {
        mpidr_affinity: (1 << 32) | 0x400,
        core_group: 1,
    }];
    let board = BoardInfo { core_groups: CORE_GROUPS, cpus: CPUS, ..RK3399 };
    board.validate().unwrap();
    for (&cpu, asid_bits) in CPUS.iter().zip([16, 8]) {
        let group = board.core_group_for_mpidr(cpu.mpidr_affinity).unwrap();
        assert_eq!(group.model, "cortex-a72");
        assert_eq!(group.parameters.asid_bits, asid_bits);
    }
    assert!(board.core_group_for_mpidr(0x500).is_none());
}

#[test]
fn heterogeneous_board_accepts_valid_cpu_assignments() {
    let info = heterogeneous();
    info.validate().unwrap();
    assert_eq!(info.cpus.len(), 3);
    assert_eq!(info.cpus.iter().map(|cpu| cpu.core_group).collect::<Vec<_>>(), [0, 1, 1]);
}

#[test]
fn core_group_selections_do_not_leak_between_groups() {
    // 第二组选了 Atomics，第一组的内核策略却要求 Lse。
    const MISSING: &[CoreGroup] =
        &[TWO_GROUPS[1], CoreGroup { kernel_codegen: &[Codegen::Lse], ..A72 }];
    let info = heterogeneous();
    let [first, second] = TWO_GROUPS else { unreachable!() };
    // 板级选择对两组都生效，核心级选择只对本组生效。
    assert!(info.has(*first, Capability::Gicv3));
    assert!(info.has(*second, Capability::Gicv3));
    assert!(!info.has(*first, Capability::Atomics));
    assert!(info.has(*second, Capability::Atomics));
    // 一组缺少前提能力时，即使另一组具备也不能通过。
    let broken = BoardInfo { core_groups: MISSING, ..info };
    assert_eq!(broken.validate(), Err(ConfigError::MissingCapability(Capability::Atomics)));
}

#[test]
fn dma_alignment_must_fit_supported_page_granularity() {
    let mut info = BoardId::QemuVirtCortexA72.info();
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
    let original = BoardId::QemuVirtCortexA72.info();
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
fn codegen_does_not_silently_enable_missing_capabilities() {
    const LSE: &[CoreGroup] = &[CoreGroup { kernel_codegen: &[Codegen::Lse], ..A72 }];
    const NEON: &[CoreGroup] = &[CoreGroup { kernel_codegen: &[Codegen::Neon], ..A72 }];
    let mut info = BoardId::QemuVirtCortexA72.info();
    info.core_groups = LSE;
    assert_eq!(info.validate(), Err(ConfigError::MissingCapability(Capability::Atomics)));
    info.core_groups = NEON;
    assert_eq!(info.validate(), Err(ConfigError::CodegenScope(Codegen::Neon, Scope::Kernel)));
    assert!(info.has(A72, Capability::Fp));
    assert!(info.has(A72, Capability::Asimd));
}

#[test]
fn rejects_capability_dependencies_conflicts_and_missing_parameters() {
    const SVE: &[CoreGroup] = &[CoreGroup { enable: &[Capability::Sve], ..A72 }];
    const CONFLICT: &[CoreGroup] = &[CoreGroup {
        enable: &[Capability::ErratumAmpereErratumAc03Cpu38, Capability::HwAf],
        ..A72
    }];
    let original = BoardId::QemuVirtCortexA53.info();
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
        for &dep in cap.definition().requires {
            visit(dep, path);
        }
        path.pop();
    }
    let mut ids = BTreeSet::new();
    for &capability in Capability::ALL {
        let definition = capability.definition();
        assert!(ids.insert(definition.id));
        assert_eq!(
            definition.status == Status::Implemented,
            matches!(
                capability,
                Capability::Fp
                    | Capability::Asimd
                    | Capability::Crc32
                    | Capability::Atomics
                    | Capability::Gicv3
                    | Capability::CacheIdc
            )
        );
        visit(capability, &mut Vec::new());
    }
    assert_eq!(Capability::ALL.len(), 210);
    assert_eq!(Codegen::ALL.len(), 35);
    assert_eq!(Parameter::ALL.len(), 12);
}

#[test]
fn runtime_manifests_only_depend_on_runtime_interfaces() {
    let kernel: Value = toml::from_str(include_str!("../../../moana/Cargo.toml")).unwrap();
    let user: Value = toml::from_str(include_str!("../../../moana_std/Cargo.toml")).unwrap();
    for manifest in [&kernel, &user] {
        // 配置只经由配置 trait 传入，运行库不声明板型 feature，也不依赖板型目录。
        assert!(manifest.get("features").is_none());
        let deps = manifest.get("dependencies").and_then(Value::as_table);
        for forbidden in ["moaboards", "moa_board", "moa_cpumask"] {
            assert!(!deps.is_some_and(|deps| deps.contains_key(forbidden)));
        }
    }
}
