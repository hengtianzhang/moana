//! 加载器的共同编译基线和执行核心约束。

use moaboards::{
    BoardId, BoardInfo, Capability, Codegen, ConfigError, CoreGroup, CoreParameters, Cpu,
    LoaderRequirements, Scope,
};

const A53: CoreGroup = BoardId::QemuVirtCortexA53.info().core_groups[0];
const A76: CoreGroup = BoardId::QemuVirtCortexA76.info().core_groups[0];

const MIXED_BOARD: BoardInfo = BoardInfo {
    core_groups: &[A53, A76],
    cpus: &[
        Cpu { mpidr_affinity: 0, core_group: 0 },
        Cpu { mpidr_affinity: 0x400, core_group: 1 },
        Cpu { mpidr_affinity: 0x600, core_group: 1 },
    ],
    qemu: None,
    ..BoardId::QemuVirtCortexA53.info()
};

#[test]
fn selects_only_the_requested_part_of_the_common_kernel_baseline() {
    const CORE: CoreGroup = CoreGroup {
        enable: &[Capability::Crc32, Capability::Atomics, Capability::CacheIdc],
        ..A76
    };
    let board = BoardInfo { core_groups: &[CORE, CORE], ..MIXED_BOARD };
    let requirements = LoaderRequirements {
        codegen: &[Codegen::Crc],
        capabilities: &[Capability::CacheIdc],
        ..LoaderRequirements::default()
    };
    let plan = board.loader_plan(&[0, 0x400, 0x600], requirements).unwrap();
    assert_eq!(plan.target(), board.build.kernel.triple);
    assert_eq!(plan.common_codegen(), &[Codegen::Crc, Codegen::Lse]);
    assert!(plan.capabilities().contains(&Capability::Crc32));
    assert!(plan.capabilities().contains(&Capability::CacheIdc));
    assert_eq!(plan.capabilities().len(), 2);
    assert!(plan.rustflags().iter().any(|flag| flag == "-Ctarget-feature=+crc"));
    assert!(!plan.rustflags().iter().any(|flag| flag.contains("+lse")));
}

#[test]
fn limits_the_intersection_to_the_cores_that_execute_the_loader() {
    let requirements =
        LoaderRequirements { codegen: &[Codegen::Lse], ..LoaderRequirements::default() };
    let plan = MIXED_BOARD.loader_plan(&[0x400, 0x600], requirements).unwrap();
    assert!(plan.rustflags().iter().any(|flag| flag == "-Ctarget-feature=+lse"));
    assert_eq!(
        MIXED_BOARD.loader_plan(&[0, 0x400], requirements).unwrap_err(),
        ConfigError::LoaderCodegenUnavailable(Codegen::Lse)
    );
}

#[test]
fn takes_the_two_cache_step_minima_independently() {
    const GROUPS: &[CoreGroup] = &[
        CoreGroup {
            parameters: CoreParameters {
                icache_maintenance_step_bytes: 32,
                dcache_maintenance_step_bytes: 128,
                ..A53.parameters
            },
            ..A53
        },
        CoreGroup {
            parameters: CoreParameters {
                icache_maintenance_step_bytes: 128,
                dcache_maintenance_step_bytes: 64,
                ..A76.parameters
            },
            ..A76
        },
    ];
    let board = BoardInfo { core_groups: GROUPS, ..MIXED_BOARD };
    let plan = board.loader_plan(&[0, 0x400], LoaderRequirements::default()).unwrap();
    assert_eq!(plan.icache_maintenance_step_bytes(), 32);
    assert_eq!(plan.dcache_maintenance_step_bytes(), 64);

    let plan = board.loader_plan(&[0x400], LoaderRequirements::default()).unwrap();
    assert_eq!(plan.icache_maintenance_step_bytes(), 128);
    assert_eq!(plan.dcache_maintenance_step_bytes(), 64);
}

#[test]
fn merges_required_workarounds_from_any_executing_group() {
    const GROUPS: &[CoreGroup] =
        &[CoreGroup { enable: &[Capability::Crc32, Capability::Erratum2441007], ..A53 }, A76];
    let board = BoardInfo { core_groups: GROUPS, ..MIXED_BOARD };
    let requirements = LoaderRequirements {
        workarounds: &[Capability::Erratum2441007],
        ..LoaderRequirements::default()
    };
    assert_eq!(
        board.loader_plan(&[0, 0x400], requirements).unwrap_err(),
        ConfigError::Unimplemented(Capability::Erratum2441007)
    );
    let plan = board.loader_plan(&[0x400], requirements).unwrap();
    assert!(plan.capabilities().is_empty());
}

#[test]
fn rk3399_a72_reports_unimplemented_spectre_workarounds() {
    let board = BoardId::Rk3399.info();
    for workaround in [Capability::MitigationV4, Capability::MitigationBhb] {
        let requirements =
            LoaderRequirements { workarounds: &[workaround], ..LoaderRequirements::default() };
        assert_eq!(
            board.loader_plan(&[0x100], requirements).unwrap_err(),
            ConfigError::Unimplemented(workaround)
        );
    }
}

#[test]
fn inherits_mandatory_linker_fixes_without_an_explicit_request() {
    const GROUPS: &[CoreGroup] =
        &[CoreGroup { enable: &[Capability::Crc32, Capability::Erratum843419], ..A53 }, A76];
    let board = BoardInfo { core_groups: GROUPS, ..MIXED_BOARD };
    let requirements = LoaderRequirements::default();
    assert_eq!(
        board.loader_plan(&[0, 0x400], requirements).unwrap_err(),
        ConfigError::Unimplemented(Capability::Erratum843419)
    );
    board.loader_plan(&[0x400], requirements).unwrap();
}

#[test]
fn rejects_user_only_settings_and_invalid_cpu_selection() {
    let board = BoardId::QemuVirtCortexA53.info();
    let empty = LoaderRequirements::default();
    assert_eq!(board.loader_plan(&[], empty).unwrap_err(), ConfigError::NoLoaderCpus);
    assert_eq!(
        board.loader_plan(&[0x100], empty).unwrap_err(),
        ConfigError::UnknownLoaderCpu(0x100)
    );
    assert_eq!(
        board
            .loader_plan(&[0], LoaderRequirements { codegen: &[Codegen::Neon], ..empty })
            .unwrap_err(),
        ConfigError::CodegenScope(Codegen::Neon, Scope::Kernel)
    );
    assert_eq!(
        board
            .loader_plan(&[0], LoaderRequirements { capabilities: &[Capability::Fp], ..empty })
            .unwrap_err(),
        ConfigError::MissingCapability(Capability::Fp)
    );
}
