//! 板级关联常量、核心组、依赖约束与运行参数边界。

use std::collections::BTreeSet;

use moaboards::{
    BoardId, BoardInfo, BoardSpec, Capability, Codegen, ConfigError, ConstValue, CoreGroup,
    CoreParameters, CorePlan, Cpu, Parameter, QemuVirtCortexA53, QemuVirtCortexA53Up,
    QemuVirtCortexA72, QemuVirtCortexA76, Range, Rk3588, Scope, Status, Switch, TranslationMode,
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

/// 不带 `QEMU` 配置的两组异构板型。
const fn heterogeneous() -> BoardInfo {
    BoardInfo {
        core_groups: TWO_GROUPS,
        cpus: MIXED_CPUS,
        qemu: None,
        ..BoardId::QemuVirtCortexA72.info()
    }
}

fn qemu_boards() -> impl Iterator<Item = BoardId> {
    BoardId::ALL.iter().copied().filter(|id| id.info().qemu.is_some())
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
        assert_eq!(info.cpus, B::CPUS);
        assert_eq!(info.parameters.va_bits, B::PARAMETERS.va_bits);
        if let Some(qemu) = info.qemu {
            assert!(qemu.cpus.max <= info.cpus.len());
        }
        assert_eq!(BoardId::find(info.name), Some(info.id));
    }
    check::<QemuVirtCortexA53>();
    check::<QemuVirtCortexA53Up>();
    check::<QemuVirtCortexA72>();
    check::<QemuVirtCortexA76>();
    check::<Rk3588>();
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
    for id in qemu_boards() {
        id.info().validate().unwrap();
        let plan = id.build_plan().unwrap();
        assert_eq!(plan.board().parameters.va_bits, 48);
    }
}

#[test]
fn rk3588_tracks_hardware_groups_and_reports_unimplemented_capabilities() {
    let id = BoardId::find("rk3588").unwrap();
    assert_eq!(id, BoardId::Rk3588);
    let board = id.info();
    board.validate().unwrap();
    assert_eq!(board.cpus.len(), 8);
    assert_eq!(board.parameters.counter_frequency_hz, 24_000_000);
    assert!(board.kernel_load_address.is_none());

    assert_eq!(
        board.cpus.iter().map(|cpu| (cpu.mpidr_affinity, cpu.core_group)).collect::<Vec<_>>(),
        [
            (0, 0),
            (0x100, 0),
            (0x200, 0),
            (0x300, 0),
            (0x400, 1),
            (0x500, 1),
            (0x600, 1),
            (0x700, 1)
        ]
    );
    let [a55, a76] = board.core_groups else { panic!("expected A55 and A76 core groups") };
    assert_eq!(a55.model, "cortex-a55");
    assert_eq!(a76.model, "cortex-a76");
    assert!(board.has(*a55, Capability::Atomics));
    assert!(board.has(*a76, Capability::Atomics));
    assert!(board.has(*a55, Capability::CacheIdc));
    assert!(board.has(*a76, Capability::CacheIdc));
    assert!(!board.has(*a55, Capability::HwDbm));
    assert!(board.has(*a76, Capability::HwDbm));

    let blockers: Vec<_> = board.unimplemented_capabilities().collect();
    assert_eq!(blockers.first(), Some(&(0, Capability::Evtstrm)));
    assert!(blockers.contains(&(0, Capability::Erratum1024718)));
    assert!(blockers.contains(&(0, Capability::Erratum1530923)));
    assert!(blockers.contains(&(0, Capability::Erratum2441007)));
    assert!(!blockers.contains(&(1, Capability::Erratum1286807)));
    assert!(blockers.contains(&(1, Capability::Erratum3194386)));
    for group in 0..2 {
        assert!(blockers.contains(&(group, Capability::ErratumRockchipErratum3588001)));
        assert!(blockers.contains(&(group, Capability::ErratumCve202510263)));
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
    const A76: CoreGroup = BoardId::Rk3588.info().core_groups[1];
    const CORE_GROUPS: &[CoreGroup] =
        &[A76, CoreGroup { parameters: CoreParameters { asid_bits: 8, ..A76.parameters }, ..A76 }];
    const CPUS: &[Cpu] = &[Cpu { mpidr_affinity: 0x400, core_group: 0 }, Cpu {
        mpidr_affinity: (1 << 32) | 0x400,
        core_group: 1,
    }];
    let board = BoardInfo { core_groups: CORE_GROUPS, cpus: CPUS, ..BoardId::Rk3588.info() };
    board.validate().unwrap();
    for (&cpu, asid_bits) in CPUS.iter().zip([16, 8]) {
        let group = board.core_group_for_mpidr(cpu.mpidr_affinity).unwrap();
        assert_eq!(group.model, "cortex-a76");
        assert_eq!(group.parameters.asid_bits, asid_bits);
    }
    assert!(board.core_group_for_mpidr(0x500).is_none());
}

#[test]
fn qemu_boards_have_exactly_one_core_group() {
    let info = BoardInfo { qemu: BoardId::QemuVirtCortexA72.info().qemu, ..heterogeneous() };
    assert_eq!(info.validate(), Err(ConfigError::Cores));
}

#[test]
fn boards_without_qemu_build_but_cannot_run() {
    let info = heterogeneous();
    info.validate().unwrap();
    assert_eq!(info.cpus.len(), 3);
    assert_eq!(info.cpus.iter().map(|cpu| cpu.core_group).collect::<Vec<_>>(), [0, 1, 1]);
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
    let broken = BoardInfo { core_groups: MISSING, ..info };
    assert_eq!(broken.validate(), Err(ConfigError::MissingCapability(Capability::Atomics)));
}

#[test]
fn dma_alignment_constant_is_scoped_to_the_kernel_config() {
    for id in qemu_boards() {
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
    for id in qemu_boards() {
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
    info.core_groups = NARROW_ASID;
    assert_eq!(info.validate(), Err(ConfigError::Parameter(Parameter::AsidBits)));
    info = original;
    info.core_groups = WIDE_PA;
    assert_eq!(info.validate(), Err(ConfigError::Translation));
    info = original;
    info.parameters.translation_mode = TranslationMode::Lpa;
    assert_eq!(info.validate(), Err(ConfigError::Translation));
    info = original;
    let mut qemu = info.qemu.unwrap();
    qemu.topology.clusters_per_socket = 3;
    info.qemu = Some(qemu);
    assert_eq!(info.validate(), Err(ConfigError::CpuRange));
    info = original;
    info.kernel_load_address = info.kernel_load_address.map(|address| address + 4096);
    assert_eq!(info.validate(), Err(ConfigError::LoadAddress));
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
    for id in qemu_boards() {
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
    for id in qemu_boards() {
        let plan = id.build_plan().unwrap();
        let board = plan.board();
        let qemu = board.qemu.unwrap();
        let args =
            plan.qemu_args(qemu.cpus.default, &format!("{}M", qemu.memory_mib.default)).unwrap();
        assert!(args.iter().any(|a| a.contains(&format!("maxcpus={}", qemu.cpus.default))));
        assert!(args.windows(2).any(|pair| pair == ["-cpu", board.core_groups[0].model]));
        assert!(plan.qemu_args(board.cpus.len() + 1, "2G").is_err());
        assert!(plan.qemu_args(qemu.cpus.default, "18446744073709551615T").is_err());
    }
}

#[test]
fn qemu_cpu_topology_uses_the_selected_cpu_count() {
    let plan = BoardId::QemuVirtCortexA76.build_plan().unwrap();
    let members = |cpus| {
        plan.qemu_cpu_topology(cpus)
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
    assert_eq!(members(16).len(), plan.board().cpus.len());
    assert_eq!(plan.qemu_cpu_topology(6).err(), Some(ConfigError::RuntimeCpus(6)));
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
    for id in qemu_boards() {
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
