//! 加载器的共同编译基线和执行核心约束。

use moatargets::{
    Capability, Codegen, ConfigError, ConstValue, CoreGroup, CoreParameters, Cpu, LoaderPlan,
    LoaderRequirements, Parameter, Scope, TargetId, TargetSpec,
};

const A53: CoreGroup = TargetId::QemuVirtCortexA53.spec().core_groups[0];
const A76: CoreGroup = TargetId::QemuVirtCortexA76.spec().core_groups[0];

const MIXED_TARGET: TargetSpec = TargetSpec {
    core_groups: &[A53, A76],
    cpus: &[
        Cpu { mpidr_affinity: 0, core_group: 0 },
        Cpu { mpidr_affinity: 0x400, core_group: 1 },
        Cpu { mpidr_affinity: 0x600, core_group: 1 },
    ],
    ..TargetId::QemuVirtCortexA53.spec()
};

#[test]
fn selects_only_the_requested_part_of_the_common_kernel_baseline() {
    const CORE: CoreGroup = CoreGroup {
        enable: &[Capability::Crc32, Capability::Atomics, Capability::CacheIdc],
        ..A76
    };
    let target = TargetSpec { core_groups: &[CORE, CORE], ..MIXED_TARGET };
    let requirements = LoaderRequirements {
        codegen: &[Codegen::Crc],
        capabilities: &[Capability::CacheIdc],
        ..LoaderRequirements::default()
    };
    let plan = target.loader_plan(&[0, 0x400, 0x600], requirements).unwrap();
    assert_eq!(plan.target_triple(), target.build.kernel.triple);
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
    let plan = MIXED_TARGET.loader_plan(&[0x400, 0x600], requirements).unwrap();
    assert!(plan.rustflags().iter().any(|flag| flag == "-Ctarget-feature=+lse"));
    assert_eq!(
        MIXED_TARGET.loader_plan(&[0, 0x400], requirements).unwrap_err(),
        ConfigError::LoaderCodegenUnavailable(Codegen::Lse)
    );
}

#[test]
fn boot_constants_follow_the_executing_core_groups() {
    const GROUPS: &[CoreGroup] = &[
        CoreGroup {
            parameters: CoreParameters {
                asid_bits: 8,
                icache_maintenance_step_bytes: 32,
                dcache_line_bytes: 128,
                dcache_maintenance_step_bytes: 128,
                ..A53.parameters
            },
            ..A53
        },
        CoreGroup {
            parameters: CoreParameters {
                pa_bits: 44,
                icache_line_bytes: 128,
                icache_maintenance_step_bytes: 128,
                dcache_maintenance_step_bytes: 64,
                ..A76.parameters
            },
            ..A76
        },
    ];
    let target = TargetSpec { core_groups: GROUPS, ..MIXED_TARGET };
    let value = |plan: &LoaderPlan, name: &str| {
        plan.constants().iter().find(|item| item.name == name).unwrap().value.clone()
    };
    let plan = target.loader_plan(&[0, 0x400], LoaderRequirements::default()).unwrap();
    assert_eq!(value(&plan, "ICACHE_MAINTENANCE_STEP_BYTES"), ConstValue::U32(32));
    assert_eq!(value(&plan, "DCACHE_MAINTENANCE_STEP_BYTES"), ConstValue::U32(64));
    assert_eq!(value(&plan, "DCACHE_LINE_BYTES"), ConstValue::U32(64));
    assert_eq!(value(&plan, "ICACHE_PIPT"), ConstValue::Bool(false));
    assert_eq!(value(&plan, "PA_BITS"), ConstValue::U8(40));
    assert_eq!(value(&plan, "ASID_BITS"), ConstValue::U8(8));
    assert_eq!(value(&plan, "IRQCHIP"), ConstValue::Irqchip(target.irqchip));
    let ConstValue::CpuCap(cap) = value(&plan, "CPU_CAP") else { panic!() };
    assert!(cap.has_crc32 && !cap.has_atomics);

    let plan = target.loader_plan(&[0x400], LoaderRequirements::default()).unwrap();
    assert_eq!(value(&plan, "ICACHE_MAINTENANCE_STEP_BYTES"), ConstValue::U32(128));
    assert_eq!(value(&plan, "DCACHE_MAINTENANCE_STEP_BYTES"), ConstValue::U32(64));
    assert_eq!(value(&plan, "ICACHE_PIPT"), ConstValue::Bool(true));
    assert_eq!(value(&plan, "PA_BITS"), ConstValue::U8(44));
    assert_eq!(value(&plan, "ASID_BITS"), ConstValue::U8(16));
    let ConstValue::CpuCap(cap) = value(&plan, "CPU_CAP") else { panic!() };
    assert!(cap.has_crc32 && cap.has_atomics);
}

#[test]
fn rejects_cache_steps_larger_than_the_core_line() {
    const BAD_I: CoreGroup =
        CoreGroup { parameters: CoreParameters { icache_line_bytes: 32, ..A53.parameters }, ..A53 };
    const BAD_D: CoreGroup =
        CoreGroup { parameters: CoreParameters { dcache_line_bytes: 32, ..A53.parameters }, ..A53 };
    for (groups, parameter) in [
        (&[BAD_I, A76], Parameter::IcacheMaintenanceStepBytes),
        (&[BAD_D, A76], Parameter::DcacheMaintenanceStepBytes),
    ] {
        let target = TargetSpec { core_groups: groups, ..MIXED_TARGET };
        let error = ConfigError::Parameter(parameter);
        assert_eq!(target.validate().unwrap_err(), error);
        assert_eq!(target.loader_plan(&[0], LoaderRequirements::default()).unwrap_err(), error);
    }
}

#[test]
fn merges_required_workarounds_from_any_executing_group() {
    const GROUPS: &[CoreGroup] =
        &[CoreGroup { enable: &[Capability::Crc32, Capability::Erratum2441007], ..A53 }, A76];
    let target = TargetSpec { core_groups: GROUPS, ..MIXED_TARGET };
    let requirements = LoaderRequirements {
        workarounds: &[Capability::Erratum2441007],
        ..LoaderRequirements::default()
    };
    assert_eq!(
        target.loader_plan(&[0, 0x400], requirements).unwrap_err(),
        ConfigError::Unimplemented(Capability::Erratum2441007)
    );
    let plan = target.loader_plan(&[0x400], requirements).unwrap();
    assert!(plan.capabilities().is_empty());
}

#[test]
fn rk3399_a72_reports_unimplemented_spectre_workarounds() {
    let target = TargetId::Rk3399.spec();
    for workaround in [Capability::MitigationV4, Capability::MitigationBhb] {
        let requirements =
            LoaderRequirements { workarounds: &[workaround], ..LoaderRequirements::default() };
        assert_eq!(
            target.loader_plan(&[0x100], requirements).unwrap_err(),
            ConfigError::Unimplemented(workaround)
        );
    }
}

#[test]
fn inherits_mandatory_linker_fixes_without_an_explicit_request() {
    const GROUPS: &[CoreGroup] =
        &[CoreGroup { enable: &[Capability::Crc32, Capability::Erratum843419], ..A53 }, A76];
    let target = TargetSpec { core_groups: GROUPS, ..MIXED_TARGET };
    let requirements = LoaderRequirements::default();
    assert_eq!(
        target.loader_plan(&[0, 0x400], requirements).unwrap_err(),
        ConfigError::Unimplemented(Capability::Erratum843419)
    );
    target.loader_plan(&[0x400], requirements).unwrap();
}

#[test]
fn rejects_user_only_settings_and_invalid_cpu_selection() {
    let target = TargetId::QemuVirtCortexA53.spec();
    let empty = LoaderRequirements::default();
    assert_eq!(target.loader_plan(&[], empty).unwrap_err(), ConfigError::NoLoaderCpus);
    assert_eq!(
        target.loader_plan(&[0x100], empty).unwrap_err(),
        ConfigError::UnknownLoaderCpu(0x100)
    );
    assert_eq!(
        target
            .loader_plan(&[0], LoaderRequirements { codegen: &[Codegen::Neon], ..empty })
            .unwrap_err(),
        ConfigError::CodegenScope(Codegen::Neon, Scope::Kernel)
    );
    assert_eq!(
        target
            .loader_plan(&[0], LoaderRequirements { capabilities: &[Capability::Fp], ..empty })
            .unwrap_err(),
        ConfigError::MissingCapability(Capability::Fp)
    );
}
