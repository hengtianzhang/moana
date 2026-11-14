//! 板级关联常量、核心组、依赖约束与运行参数边界。

use std::collections::BTreeSet;

use moaboards::{
    BoardId, BoardInfo, BoardSpec, Capability, Codegen, ConfigError, ConstValue, CoreGroup,
    CoreParameters, CorePlan, Parameter, QemuVirtCortexA53, QemuVirtCortexA53Up, QemuVirtCortexA72,
    QemuVirtCortexA76, Range, Scope, Status, Switch, TranslationMode,
};
use toml::Value;

/// A72 板型的核心组，供构造测试板型使用。
const A72: CoreGroup = BoardId::QemuVirtCortexA72.info().cores[0];

/// 两个核心组：第一组与 A72 相同，第二组额外选择 `Atomics` 和 `Lse`。
const TWO_GROUPS: &[CoreGroup] = &[CoreGroup { cores: 4, ..A72 }, CoreGroup {
    model: "cortex-a76",
    cores: 4,
    enable: &[Capability::Crc32, Capability::Atomics],
    kernel_codegen: &[Codegen::Crc, Codegen::Lse],
    user_codegen: &[Codegen::Crc, Codegen::Lse],
    ..A72
}];

/// 不带 `QEMU` 配置的两组异构板型。
const fn heterogeneous() -> BoardInfo {
    BoardInfo { cores: TWO_GROUPS, qemu: None, ..BoardId::QemuVirtCortexA72.info() }
}

/// 取核心组某侧的配置常量。
fn constant(core: &CorePlan, scope: Scope, name: &str) -> Option<ConstValue> {
    core.constants(scope).into_iter().find(|item| item.name == name).map(|item| item.value)
}

/// 按声明顺序取出配置 trait 中的关联常量名与类型。
fn trait_constants(source: &str, name: &str) -> Vec<(String, String)> {
    let start = source.find(&format!("pub trait {name} {{")).unwrap();
    let body = &source[start..source[start..].find("\n}").unwrap() + start];
    body.lines()
        .filter_map(|line| line.trim().strip_prefix("const ")?.strip_suffix(';'))
        .map(|decl| {
            let (name, ty) = decl.split_once(':').unwrap();
            (name.trim().to_owned(), ty.trim().to_owned())
        })
        .collect()
}

#[test]
fn board_specs_are_the_single_parameter_source() {
    fn check<B: BoardSpec>() {
        let info = BoardInfo::of::<B>();
        assert_eq!(info.name, B::NAME);
        assert_eq!(info.cpus(), B::CORES.iter().map(|core| core.cores).sum::<usize>());
        assert_eq!(info.parameters.va_bits, B::PARAMETERS.va_bits);
        assert!(info.qemu.unwrap().cpus.max <= info.cpus());
        assert_eq!(BoardId::find(info.name), Some(info.id));
    }
    check::<QemuVirtCortexA53>();
    check::<QemuVirtCortexA53Up>();
    check::<QemuVirtCortexA72>();
    check::<QemuVirtCortexA76>();
    assert!(BoardId::find("unknown").is_none());
}

#[test]
fn qemu_range_cannot_exceed_board_cores() {
    let mut info = BoardId::QemuVirtCortexA76.info();
    let mut qemu = info.qemu.unwrap();
    qemu.cpus.max = 20;
    info.qemu = Some(qemu);
    assert_eq!(info.validate(), Err(ConfigError::CpuRange));
}

#[test]
fn baseline_boards_have_build_plans() {
    for &id in BoardId::ALL {
        id.info().validate().unwrap();
        let plan = id.build_plan().unwrap();
        assert_eq!(plan.board().parameters.va_bits, 48);
    }
}

#[test]
fn core_groups_must_be_present_and_non_empty() {
    const ZERO: &[CoreGroup] = &[CoreGroup { cores: 0, ..A72 }];
    let mut info = heterogeneous();
    info.cores = &[];
    assert_eq!(info.validate(), Err(ConfigError::Cores));
    info.cores = ZERO;
    assert_eq!(info.validate(), Err(ConfigError::Cores));
}

#[test]
fn qemu_boards_have_exactly_one_core_group() {
    let info = BoardInfo { cores: TWO_GROUPS, ..BoardId::QemuVirtCortexA72.info() };
    assert_eq!(info.validate(), Err(ConfigError::Cores));
}

#[test]
fn boards_without_qemu_build_but_cannot_run() {
    let info = heterogeneous();
    info.validate().unwrap();
    assert_eq!(info.cpus(), 8);
    assert_eq!(info.validate_run(1, 512), Err(ConfigError::NoQemu));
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
    let broken = BoardInfo { cores: MISSING, ..info };
    assert_eq!(broken.validate(), Err(ConfigError::MissingCapability(Capability::Atomics)));
}

#[test]
fn dma_alignment_constant_is_scoped_to_the_kernel_config() {
    for &id in BoardId::ALL {
        let plan = id.build_plan().unwrap();
        let expected = plan
            .board()
            .parameters
            .dma_cache_alignment_bytes
            .map_or(0, |alignment| usize::try_from(alignment).unwrap());
        for core in plan.cores() {
            assert_eq!(
                constant(&core, Scope::Kernel, "DMA_CACHE_ALIGNMENT"),
                Some(ConstValue::Usize(expected))
            );
            assert_eq!(constant(&core, Scope::User, "DMA_CACHE_ALIGNMENT"), None);
        }
    }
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
fn runtime_ranges_enforce_topology_and_limits() {
    for &id in BoardId::ALL {
        let info = id.info();
        let qemu = info.qemu.unwrap();
        let cpus = qemu.cpus;
        let memory = qemu.memory_mib;
        info.validate_run(cpus.min, memory.min).unwrap();
        info.validate_run(cpus.max, memory.max).unwrap();
        info.validate_run(cpus.default, memory.default).unwrap();
        assert!(matches!(info.validate_run(0, memory.default), Err(ConfigError::RuntimeCpus(0))));
        assert!(info.validate_run(cpus.max + 1, memory.default).is_err());
        assert!(info.validate_run(cpus.default, memory.max + 1).is_err());
    }
    let info = BoardId::QemuVirtCortexA76.info();
    assert!(info.validate_run(6, 4096).is_err());
    assert!(info.validate_run(8, 1536).is_err());
}

#[test]
fn rejects_invalid_numeric_and_joint_translation_parameters() {
    const NARROW_ASID: &[CoreGroup] =
        &[CoreGroup { parameters: CoreParameters { asid_bits: 12, ..A72.parameters }, ..A72 }];
    const WIDE_PA: &[CoreGroup] =
        &[CoreGroup { parameters: CoreParameters { pa_bits: 52, ..A72.parameters }, ..A72 }];
    let original = BoardId::QemuVirtCortexA72.info();
    let mut info = original;
    info.cores = NARROW_ASID;
    assert_eq!(info.validate(), Err(ConfigError::Parameter(Parameter::AsidBits)));
    info = original;
    info.cores = WIDE_PA;
    assert_eq!(info.validate(), Err(ConfigError::Translation));
    info = original;
    info.parameters.translation_mode = TranslationMode::Lpa;
    assert_eq!(info.validate(), Err(ConfigError::Translation));
    info = original;
    let mut qemu = info.qemu.unwrap();
    qemu.topology.clusters = 3;
    info.qemu = Some(qemu);
    assert_eq!(info.validate(), Err(ConfigError::CpuRange));
    info = original;
    info.kernel_load_address += 4096;
    assert_eq!(info.validate(), Err(ConfigError::LoadAddress));
}

#[test]
fn codegen_does_not_silently_enable_missing_capabilities() {
    const LSE: &[CoreGroup] = &[CoreGroup { kernel_codegen: &[Codegen::Lse], ..A72 }];
    const NEON: &[CoreGroup] = &[CoreGroup { kernel_codegen: &[Codegen::Neon], ..A72 }];
    let mut info = BoardId::QemuVirtCortexA72.info();
    info.cores = LSE;
    assert_eq!(info.validate(), Err(ConfigError::MissingCapability(Capability::Atomics)));
    info.cores = NEON;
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
    info.cores = SVE;
    assert!(info.validate().is_err());
    info = original;
    info.cores = CONFLICT;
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
    assert_eq!(Capability::ALL.len(), 208);
    assert_eq!(Codegen::ALL.len(), 35);
    assert_eq!(Parameter::ALL.len(), 12);
}

#[test]
fn memory_range_overflow_is_rejected() {
    let mut info = BoardId::QemuVirtCortexA76.info();
    let mut qemu = info.qemu.unwrap();
    qemu.memory_mib = Range { default: 1, min: 1, max: usize::MAX, step: 1 };
    info.qemu = Some(qemu);
    assert_eq!(info.validate(), Err(ConfigError::MemoryRange));
}

#[test]
fn generated_constants_match_the_runtime_config_traits() {
    let kernel = trait_constants(include_str!("../../../moana/src/config.rs"), "Config");
    // 多内核下每个内核实例只管理一个核心，配置 trait 不声明 CPU 容量常量。
    assert!(!kernel.iter().any(|(name, _)| name.starts_with("CPUS")));
    for &id in BoardId::ALL {
        let plan = id.build_plan().unwrap();
        for core in plan.cores() {
            // 生成清单与 trait 声明逐项一致：名称、类型和顺序都相同，不多也不少。
            let generated: Vec<(String, String)> = core
                .constants(Scope::Kernel)
                .into_iter()
                .map(|item| (item.name.to_owned(), item.value.ty().to_owned()))
                .collect();
            assert_eq!(generated, kernel, "{}", id.name());
            // moana_std 尚未声明配置 trait，用户侧不得生成常量。
            assert!(core.constants(Scope::User).is_empty(), "{}", id.name());
        }
    }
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

#[test]
fn qemu_arguments_validate_memory_and_cpu_topology() {
    for &id in BoardId::ALL {
        let plan = id.build_plan().unwrap();
        let board = plan.board();
        let qemu = board.qemu.unwrap();
        let args =
            plan.qemu_args(qemu.cpus.default, &format!("{}M", qemu.memory_mib.default)).unwrap();
        assert!(args.iter().any(|a| a.contains(&format!("maxcpus={}", qemu.cpus.default))));
        assert!(args.windows(2).any(|pair| pair == ["-cpu", board.cores[0].model]));
        assert!(plan.qemu_args(board.cpus() + 1, "2G").is_err());
        assert!(plan.qemu_args(qemu.cpus.default, "18446744073709551615T").is_err());
    }
}

#[test]
fn qemu_memory_without_a_suffix_uses_mib() {
    let plan = BoardId::QemuVirtCortexA72.build_plan().unwrap();
    let expected = plan.qemu_args(4, "2048M").unwrap();
    for memory in ["2048", "2048m", "2G", "2g", "2097152K", "2097152k"] {
        assert_eq!(plan.qemu_args(4, memory).unwrap(), expected, "{memory}");
    }
    assert!(expected.windows(2).any(|pair| pair == ["-m", "2048M"]));
    for mib in [0, 2049, 8704] {
        assert_eq!(plan.qemu_args(4, &mib.to_string()), Err(ConfigError::RuntimeMemory(mib)));
    }
}

#[test]
fn qemu_memory_rejects_invalid_units_alignment_and_overflow() {
    let plan = BoardId::QemuVirtCortexA72.build_plan().unwrap();
    for memory in ["", "M", "+2048", "2048B", "1K", "18446744073709551615", "18446744073709551615T"]
    {
        assert_eq!(plan.qemu_args(4, memory), Err(ConfigError::MemoryRange), "{memory}");
    }
}

#[test]
fn only_a76_enables_effective_idc_and_no_board_enables_dic() {
    for &id in BoardId::ALL {
        let plan = id.build_plan().unwrap();
        for core in plan.cores() {
            assert_eq!(core.has(Capability::CacheIdc), id == BoardId::QemuVirtCortexA76);
            assert!(!core.has(Capability::CacheDic));
            assert_eq!(
                constant(&core, Scope::Kernel, "CACHE_IDC"),
                Some(ConstValue::Bool(id == BoardId::QemuVirtCortexA76))
            );
            assert_eq!(constant(&core, Scope::User, "CACHE_IDC"), None);
        }
    }
}

#[test]
fn virt_ram_range_accounts_for_ram_base() {
    let mut info = BoardId::QemuVirtCortexA72.info();
    let mut qemu = info.qemu.unwrap();
    qemu.highmem = Switch::Off;
    qemu.memory_mib = Range { default: 3072, min: 3072, max: 3072, step: 1 };
    info.qemu = Some(qemu);
    info.validate().unwrap();
    qemu.memory_mib = Range { default: 3073, min: 3073, max: 3073, step: 1 };
    info.qemu = Some(qemu);
    assert_eq!(info.validate(), Err(ConfigError::MemoryRange));
}
