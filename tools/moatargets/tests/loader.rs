//! 加载器的共同编译基线和执行核心约束。

use moatargets::{
    Capability, Codegen, ConfigError, ConstValue, CoreGroup, CoreParameters, Cpu, LoaderPlan,
    Parameter, Scope, TargetId, TargetSpec,
};

const A53: CoreGroup = TargetId::QemuVirtCortexA53.spec().core_groups[0];
const A76_FULL: CoreGroup = TargetId::QemuVirtCortexA76.spec().core_groups[0];
const A76: CoreGroup = CoreGroup {
    enable: &[
        Capability::Crc32,
        Capability::Atomics,
        Capability::CacheIdc,
        Capability::Aes,
        Capability::Pmull,
        Capability::Pmuv3,
    ],
    ..A76_FULL
};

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
fn loader_uses_the_intersection_of_its_executing_groups() {
    let plan = MIXED_TARGET.loader_plan(&[0, 0x400]).unwrap();
    assert_eq!(plan.target_triple(), MIXED_TARGET.build.kernel.triple);
    assert_eq!(plan.common_codegen(), &[Codegen::Crc, Codegen::Pmuv3]);
    for cap in [Capability::Crc32, Capability::Pmuv3, Capability::Aes, Capability::Pmull] {
        assert!(plan.capabilities().contains(&cap));
    }
    for cap in [Capability::Atomics, Capability::CacheIdc] {
        assert!(!plan.capabilities().contains(&cap));
    }
    let flags = plan.rustflags().iter().filter_map(|flag| flag.strip_prefix("-Ctarget-feature="));
    assert_eq!(flags.collect::<Vec<_>>(), ["+crc,+pmuv3"]);

    let plan = MIXED_TARGET.loader_plan(&[0x400, 0x600]).unwrap();
    assert_eq!(plan.common_codegen(), &[Codegen::Crc, Codegen::Lse, Codegen::Pmuv3]);
    assert!(plan.capabilities().contains(&Capability::Atomics));
    assert!(plan.capabilities().contains(&Capability::CacheIdc));
    let flags = plan.rustflags().iter().filter_map(|flag| flag.strip_prefix("-Ctarget-feature="));
    assert_eq!(flags.collect::<Vec<_>>(), ["+crc,+lse,+pmuv3"]);
}

#[test]
fn unimplemented_capabilities_block_the_loader_when_they_are_common() {
    const A76_WITH_E0PD: CoreGroup =
        CoreGroup { enable: &[Capability::Crc32, Capability::E0pd], ..A76_FULL };
    let target = TargetSpec { core_groups: &[A53, A76_WITH_E0PD], ..MIXED_TARGET };
    target.loader_plan(&[0, 0x400]).unwrap();
    assert_eq!(
        target.loader_plan(&[0x400]).unwrap_err(),
        ConfigError::Unimplemented(Capability::E0pd)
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
    let plan = target.loader_plan(&[0, 0x400]).unwrap();
    assert_eq!(value(&plan, "ICACHE_MAINTENANCE_STEP_BYTES"), ConstValue::U32(32));
    assert_eq!(value(&plan, "DCACHE_MAINTENANCE_STEP_BYTES"), ConstValue::U32(64));
    assert_eq!(value(&plan, "DCACHE_LINE_BYTES"), ConstValue::U32(64));
    assert_eq!(value(&plan, "ICACHE_PIPT"), ConstValue::Bool(false));
    assert_eq!(value(&plan, "PA_BITS"), ConstValue::U8(40));
    assert_eq!(value(&plan, "ASID_BITS"), ConstValue::U8(8));
    assert_eq!(value(&plan, "IRQCHIP"), ConstValue::Irqchip(target.irqchip));
    let ConstValue::CpuCap(cap) = value(&plan, "CPU_CAP") else { panic!() };
    assert!(cap.has_crc32 && !cap.has_atomics);

    let plan = target.loader_plan(&[0x400]).unwrap();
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
        assert_eq!(target.loader_plan(&[0]).unwrap_err(), error);
    }
}

#[test]
fn merges_workarounds_from_any_executing_group() {
    const GROUPS: &[CoreGroup] = &[
        CoreGroup { enable: &[Capability::Crc32, Capability::Erratum2441007], ..A53 },
        CoreGroup { enable: &[Capability::Crc32, Capability::Erratum1286807], ..A76 },
    ];
    let target = TargetSpec { core_groups: GROUPS, ..MIXED_TARGET };
    assert_eq!(
        target.loader_plan(&[0, 0x400]).unwrap_err(),
        ConfigError::Unimplemented(Capability::Erratum2441007)
    );
    assert_eq!(
        target.loader_plan(&[0x400]).unwrap_err(),
        ConfigError::Unimplemented(Capability::Erratum1286807)
    );
}

#[test]
fn emits_rk3399_gic_erratum_for_every_cpu_in_a_shared_loader() {
    const GROUPS: &[CoreGroup] =
        &[CoreGroup { enable: &[Capability::ErratumRk3399Gic], ..A53 }, A76];
    let target = TargetSpec {
        core_groups: GROUPS,
        cpus: MIXED_TARGET.cpus,
        ..TargetId::QemuVirtCortexA76.spec()
    };
    for (cpus, enabled) in [(&[0, 0x400][..], true), (&[0x400][..], false)] {
        let plan = target.loader_plan(cpus).unwrap();
        let cpu_cap = plan.constants().iter().find(|item| item.name == "CPU_CAP").unwrap();
        let ConstValue::CpuCap(cap) = &cpu_cap.value else { panic!("expected CpuCap") };
        assert_eq!(cap.has_erratum_rk3399_gic, enabled);
    }
}

#[test]
fn cortex_a53_835769_is_a_target_spec_feature_for_each_image() {
    const GROUPS: &[CoreGroup] =
        &[CoreGroup { enable: &[Capability::ErratumA53835769], ..A53 }, A76];
    let target = TargetSpec { core_groups: GROUPS, ..MIXED_TARGET };
    let feature = "+fix-cortex-a53-835769";
    let mixed = target.loader_plan(&[0, 0x400]).unwrap();
    assert_eq!(mixed.target_spec_features(), [feature]);
    assert!(mixed.rustflags().iter().all(|flag| !flag.contains(feature)));
    assert!(target.loader_plan(&[0x400]).unwrap().target_spec_features().is_empty());

    let mut cores = target.build_plan().unwrap().core_groups();
    let a53 = cores.next().unwrap();
    let a76 = cores.next().unwrap();
    for scope in [Scope::Kernel, Scope::User] {
        assert_eq!(a53.target_spec_features(scope), [feature]);
        assert!(a53.rustflags(scope).iter().all(|flag| !flag.contains(feature)));
        assert!(a76.target_spec_features(scope).is_empty());
    }
}

#[test]
fn sls_hardens_generated_code_and_assembly_in_each_image() {
    const GROUPS: &[CoreGroup] = &[CoreGroup { enable: &[Capability::MitigationSls], ..A53 }, A76];
    let target = TargetSpec { core_groups: GROUPS, ..MIXED_TARGET };
    let features = ["+harden-sls-blr", "+harden-sls-retbr"];
    let cfg = "--cfg=moa_harden_sls";

    let shared = target.loader_plan(&[0, 0x400]).unwrap();
    assert_eq!(shared.target_spec_features(), features);
    assert!(shared.rustflags().iter().any(|flag| flag == cfg));
    let a76_only = target.loader_plan(&[0x400]).unwrap();
    assert!(a76_only.target_spec_features().is_empty());
    assert!(a76_only.rustflags().iter().all(|flag| flag != cfg));

    let mut cores = target.build_plan().unwrap().core_groups();
    let a53 = cores.next().unwrap();
    let a76 = cores.next().unwrap();
    for scope in [Scope::Kernel, Scope::User] {
        assert_eq!(a53.target_spec_features(scope), features);
        assert!(a53.rustflags(scope).iter().any(|flag| flag == cfg));
        assert!(a76.target_spec_features(scope).is_empty());
        assert!(a76.rustflags(scope).iter().all(|flag| flag != cfg));
    }
}

#[test]
fn inherits_mandatory_linker_fixes_from_any_executing_group() {
    const GROUPS: &[CoreGroup] =
        &[CoreGroup { enable: &[Capability::Crc32, Capability::Erratum843419], ..A53 }, A76];
    let target = TargetSpec { core_groups: GROUPS, ..MIXED_TARGET };
    let fix = "-Clink-arg=--fix-cortex-a53-843419";
    let shared = target.loader_plan(&[0, 0x400]).unwrap();
    assert!(shared.rustflags().iter().any(|flag| flag == fix));
    let a76_only = target.loader_plan(&[0x400]).unwrap();
    assert!(a76_only.rustflags().iter().all(|flag| flag != fix));

    for (index, core) in target.build_plan().unwrap().core_groups().enumerate() {
        for scope in [Scope::Kernel, Scope::User] {
            assert_eq!(core.rustflags(scope).iter().any(|flag| flag == fix), index == 0);
        }
    }
}

#[test]
fn rejects_invalid_cpu_selection() {
    let target = TargetId::QemuVirtCortexA53.spec();
    assert_eq!(target.loader_plan(&[]).unwrap_err(), ConfigError::NoLoaderCpus);
    assert_eq!(target.loader_plan(&[0x100]).unwrap_err(), ConfigError::UnknownLoaderCpu(0x100));
}
