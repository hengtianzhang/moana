//! 校验部署目标并生成配置常量和编译选项。

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use moa_boot::{IrqchipConfig, PsciConduit};
use moa_cpucap::CpuCap;
use moa_uapi::PhysAddr;

use crate::{
    BuildConfig, Capability, Codegen, ConfigError, CoreGroup, CoreParameters, Parameter, Scope,
    Status, TargetSpec, capability_definition,
};

/// 配置常量的取值，类型与运行库配置 trait 中的声明一致。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ConstValue {
    /// `bool`。
    Bool(bool),
    /// `u8`。
    U8(u8),
    /// `u16`。
    U16(u16),
    /// `u32`。
    U32(u32),
    /// `u64`。
    U64(u64),
    /// `usize`。
    Usize(usize),
    /// `PhysAddr`。
    PhysAddr(PhysAddr),
    /// `PsciConduit`。
    PsciConduit(PsciConduit),
    /// `CpuCap`。单独存放完整配置，保持其他常量紧凑。
    CpuCap(Box<CpuCap>),
    /// `IrqchipConfig`。
    Irqchip(IrqchipConfig),
}

impl ConstValue {
    /// 对应的 Rust 类型名。
    pub const fn ty(&self) -> &'static str {
        match self {
            Self::Bool(_) => "bool",
            Self::U8(_) => "u8",
            Self::U16(_) => "u16",
            Self::U32(_) => "u32",
            Self::U64(_) => "u64",
            Self::Usize(_) => "usize",
            Self::PhysAddr(_) => "PhysAddr",
            Self::PsciConduit(_) => "PsciConduit",
            Self::CpuCap(_) => "CpuCap",
            Self::Irqchip(_) => "IrqchipConfig",
        }
    }
}

/// 按 Rust 常量表达式输出，供板型的构建脚本生成实现。
impl fmt::Display for ConstValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bool(value) => value.fmt(f),
            Self::U8(value) => value.fmt(f),
            Self::U16(value) => value.fmt(f),
            Self::U32(value) => value.fmt(f),
            Self::U64(value) => value.fmt(f),
            Self::Usize(value) => value.fmt(f),
            Self::PhysAddr(value) => write!(f, "PhysAddr::from({:#x})", value.value()),
            Self::PsciConduit(value) => write!(f, "PsciConduit::{value:?}"),
            Self::CpuCap(value) => {
                if value.as_ref() == &CpuCap::NONE {
                    return f.write_str("CpuCap::NONE");
                }
                f.write_str("CpuCap {\n")?;
                for field in value.enabled_fields() {
                    writeln!(f, "        {field}: true,")?;
                }
                f.write_str("        ..CpuCap::NONE\n    }")
            },
            Self::Irqchip(IrqchipConfig::GicV2(config)) => write!(
                f,
                "IrqchipConfig::GicV2(GicV2Config::new(PhysAddr::from({:#x}), PhysAddr::from({:#x})))",
                config.distributor().value(),
                config.cpu_interface().value(),
            ),
            Self::Irqchip(IrqchipConfig::GicV3(config)) => {
                write!(
                    f,
                    "IrqchipConfig::GicV3(GicV3Config::new(PhysAddr::from({:#x}), &[",
                    config.distributor().value(),
                )?;
                for range in config.redistributors() {
                    write!(
                        f,
                        "PhysRange::new({:#x}, {:#x}),",
                        range.start.value(),
                        range.end.value(),
                    )?;
                }
                f.write_str("]))")
            },
        }
    }
}

/// 生成工程据此写出配置 trait 的关联常量。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConstItem {
    /// 关联常量名。
    pub name: &'static str,
    /// 取值。
    pub value: ConstValue,
}

/// 构建计划中一个核心组的视图，对应一份内核镜像。调用者不能自行构造。
#[derive(Debug)]
pub struct CorePlan {
    target: TargetSpec,
    core: CoreGroup,
    kernel_flags: Vec<String>,
    user_flags: Vec<String>,
}

impl CorePlan {
    /// 返回所属部署目标的配置。
    pub const fn target(&self) -> TargetSpec {
        self.target
    }

    /// 返回该核心组的定义。
    pub const fn core_group(&self) -> CoreGroup {
        self.core
    }

    /// 查询该核心组的最终能力集合。
    pub fn has(&self, capability: Capability) -> bool {
        self.target.has(self.core, capability)
    }

    /// 为内核生成板型的虚拟定时器和 PMU 溢出中断配置。
    pub const fn kernel_config_constants(&self) -> [ConstItem; 2] {
        [
            ConstItem { name: "TIMER_INTID", value: ConstValue::U16(self.target.timer_intid) },
            ConstItem { name: "PMU_INTID", value: ConstValue::U16(self.target.pmu_intid) },
        ]
    }

    /// 构建计划为该核心组提供的常量。内核侧返回完整的 `moa_boot::BootConfig`。
    pub fn constants(&self, scope: Scope) -> Vec<ConstItem> {
        core_constants(&self.target, self.core, scope)
    }

    /// 该核心组仅对指定目标生效的 rustflags，宿主工具不继承。
    pub fn rustflags(&self, scope: Scope) -> &[String] {
        match scope {
            Scope::Kernel => &self.kernel_flags,
            Scope::User => &self.user_flags,
        }
    }
}

/// 通过完整校验的构建计划。调用者不能自行构造或修改。
#[derive(Debug)]
pub struct BuildPlan {
    target: TargetSpec,
    core_groups: Vec<CorePlan>,
}

impl BuildPlan {
    /// 返回所选部署目标的配置。
    pub const fn target(&self) -> TargetSpec {
        self.target
    }

    /// 取出各核心组的构建计划，顺序与 [`TargetSpec::core_groups`] 一致。
    pub fn core_groups(self) -> impl Iterator<Item = CorePlan> {
        self.core_groups.into_iter()
    }

    fn new(target: &TargetSpec) -> Result<Self, ConfigError> {
        target.validate()?;
        target.parameters.check_boot_layout()?;
        if let Some((_, capability)) = target.unimplemented_capabilities().next() {
            return Err(ConfigError::Unimplemented(capability));
        }
        let mut core_groups = Vec::with_capacity(target.core_groups.len());
        for &core in target.core_groups {
            core_groups.push(CorePlan {
                target: *target,
                core,
                kernel_flags: core_rustflags(target, core, Scope::Kernel)?,
                user_flags: core_rustflags(target, core, Scope::User)?,
            });
        }
        Ok(Self { target: *target, core_groups })
    }
}

/// 一份加载器镜像主动使用的能力、代码生成策略及软件勘误。
#[derive(Clone, Copy, Debug, Default)]
pub struct LoaderRequirements<'a> {
    /// 加载器请求的内核侧代码生成策略。
    pub codegen: &'a [Codegen],
    /// 加载器代码要求在所有执行核心上可用的能力。
    pub capabilities: &'a [Capability],
    /// 加载器代码路径涉及的规避，在任一执行核心组选中时纳入。
    pub workarounds: &'a [Capability],
}

/// 一份加载器镜像的 Rust 目标三元组、共同编译策略和已校验的构建参数。
#[derive(Debug)]
pub struct LoaderPlan {
    target_triple: &'static str,
    common_codegen: Vec<Codegen>,
    capabilities: Vec<Capability>,
    rustflags: Vec<String>,
    constants: Vec<ConstItem>,
}

impl LoaderPlan {
    /// 加载器使用的内核侧 Rust 目标三元组。
    pub const fn target_triple(&self) -> &'static str {
        self.target_triple
    }

    /// 所有执行核心组的能力共同满足的内核侧策略。
    ///
    /// 实际启用的策略还取决于加载器请求和勘误约束。
    pub fn common_codegen(&self) -> &[Codegen] {
        &self.common_codegen
    }

    /// 加载器实际需要的能力及规避，包含依赖。
    pub fn capabilities(&self) -> &[Capability] {
        &self.capabilities
    }

    /// 传入加载器构建的编译和链接参数。
    pub fn rustflags(&self) -> &[String] {
        &self.rustflags
    }

    /// 本加载器镜像实现 `moa_boot::BootConfig` 所需的全部常量。
    pub fn constants(&self) -> &[ConstItem] {
        &self.constants
    }
}

impl TargetSpec {
    /// 为目标生成构建计划，要求普通描述符、4 KiB 页和 48 位虚拟地址。
    ///
    /// # Errors
    /// 参数不合法、缺少依赖、能力或指令开关冲突、布局与能力尚未实现时返回错误。
    pub fn build_plan(&self) -> Result<BuildPlan, ConfigError> {
        BuildPlan::new(self)
    }

    /// 为指定处理器生成共用加载器计划，处理器用完整 MPIDR affinity 指定。
    ///
    /// 按执行组的共同能力核验请求的内核编译策略，并合并这些组的强制编译和链接修复。
    /// 软件规避的适用路径由 `requirements.workarounds` 指明。
    ///
    /// # Errors
    /// 处理器归属无效，或所需能力、编译策略及规避无法满足时返回错误。
    pub fn loader_plan(
        self,
        cpu_affinities: &[u64],
        requirements: LoaderRequirements<'_>,
    ) -> Result<LoaderPlan, ConfigError> {
        if cpu_affinities.is_empty() {
            return Err(ConfigError::NoLoaderCpus);
        }
        self.validate_cpu_assignments()?;
        self.parameters.check_boot_layout()?;
        let mut group_ids = BTreeSet::new();
        for &affinity in cpu_affinities {
            let cpu = self
                .cpus
                .iter()
                .find(|cpu| cpu.mpidr_affinity == affinity)
                .ok_or(ConfigError::UnknownLoaderCpu(affinity))?;
            group_ids.insert(cpu.core_group);
        }
        let groups: Vec<_> = group_ids.into_iter().map(|index| self.core_groups[index]).collect();
        let mut baseline = groups[0].parameters;
        for parameter in [Parameter::CounterFrequencyHz, Parameter::DmaCacheAlignmentBytes] {
            if let Some(value) = parameter.value(self.parameters, baseline) {
                parameter.validate_value(value)?;
            }
        }
        for group in &groups {
            for parameter in [
                Parameter::PaBits,
                Parameter::AsidBits,
                Parameter::IcacheLineBytes,
                Parameter::DcacheLineBytes,
                Parameter::IcacheMaintenanceStepBytes,
                Parameter::DcacheMaintenanceStepBytes,
            ] {
                let value = parameter
                    .value(self.parameters, group.parameters)
                    .ok_or(ConfigError::Parameter(parameter))?;
                parameter.validate_value(value)?;
            }
            group.parameters.check_cache_steps()?;
            let p = group.parameters;
            baseline.pa_bits = baseline.pa_bits.min(p.pa_bits);
            baseline.asid_bits = baseline.asid_bits.min(p.asid_bits);
            baseline.icache_line_bytes = baseline.icache_line_bytes.min(p.icache_line_bytes);
            baseline.dcache_line_bytes = baseline.dcache_line_bytes.min(p.dcache_line_bytes);
            baseline.icache_pipt &= p.icache_pipt;
            baseline.icache_maintenance_step_bytes =
                baseline.icache_maintenance_step_bytes.min(p.icache_maintenance_step_bytes);
            baseline.dcache_maintenance_step_bytes =
                baseline.dcache_maintenance_step_bytes.min(p.dcache_maintenance_step_bytes);
        }
        let common_codegen: Vec<_> = Codegen::available(Scope::Kernel, |capability| {
            groups.iter().all(|&group| self.has_selected_capability(group, capability))
        })
        .collect();
        for &choice in requirements.codegen {
            if !choice.definition().scopes.contains(&Scope::Kernel) {
                return Err(ConfigError::CodegenScope(choice, Scope::Kernel));
            }
            if !common_codegen.contains(&choice) {
                return Err(ConfigError::LoaderCodegenUnavailable(choice));
            }
        }

        let capabilities = self.loader_capabilities(&groups, requirements)?;
        let rustflags = loader_rustflags(self.build, requirements.codegen, &capabilities)?;
        let constants =
            boot_constants(&self, baseline, |cap| groups.iter().all(|&group| self.has(group, cap)));
        Ok(LoaderPlan {
            target_triple: self.build.kernel.triple,
            common_codegen,
            capabilities,
            rustflags,
            constants,
        })
    }

    fn loader_capabilities(
        self,
        groups: &[CoreGroup],
        requirements: LoaderRequirements<'_>,
    ) -> Result<Vec<Capability>, ConfigError> {
        let codegen_requires = requirements
            .codegen
            .iter()
            .flat_map(|choice| choice.definition().requirements(requirements.codegen));
        let mut common: Vec<_> =
            requirements.capabilities.iter().copied().chain(codegen_requires).collect();
        let mut capabilities = Vec::new();
        for &capability in Capability::ALL {
            let definition = capability_definition(capability);
            let kernel = definition.kernel;
            if (requirements.workarounds.contains(&capability)
                || !kernel.target_features.is_empty()
                || !kernel.linker_fixes.is_empty())
                && groups.iter().any(|&group| self.has_selected_capability(group, capability))
            {
                capabilities.push(capability);
                common.extend_from_slice(definition.requires);
            }
        }
        let mut checked = Vec::new();
        while let Some(capability) = common.pop() {
            if checked.contains(&capability) {
                continue;
            }
            if !groups.iter().all(|&group| self.has_selected_capability(group, capability)) {
                return Err(ConfigError::MissingCapability(capability));
            }
            common.extend_from_slice(capability_definition(capability).requires);
            checked.push(capability);
        }
        for capability in checked {
            if !capabilities.contains(&capability) {
                capabilities.push(capability);
            }
        }
        for &capability in &capabilities {
            let definition = capability_definition(capability);
            if let Some(&conflict) =
                definition.conflicts.iter().find(|other| capabilities.contains(other))
            {
                return Err(ConfigError::Conflict(capability, conflict));
            }
            if definition.parameters_pending {
                return Err(ConfigError::PendingParameters(capability));
            }
            if definition.status != Status::Implemented {
                return Err(ConfigError::Unimplemented(capability));
            }
            for &group in
                groups.iter().filter(|&&group| self.has_selected_capability(group, capability))
            {
                for &parameter in definition.parameters {
                    let value = parameter
                        .value(self.parameters, group.parameters)
                        .ok_or(ConfigError::Parameter(parameter))?;
                    parameter.validate_value(value)?;
                }
            }
        }
        Ok(capabilities)
    }
}

fn boot_constants(
    target: &TargetSpec,
    core: CoreParameters,
    has: impl Fn(Capability) -> bool,
) -> Vec<ConstItem> {
    let platform = target.parameters;
    let cpu_cap = CpuCap {
        has_aes: has(Capability::Aes),
        has_asimddp: has(Capability::Asimddp),
        has_asimdhp: has(Capability::Asimdhp),
        has_asimdrdm: has(Capability::Asimdrdm),
        has_atomics: has(Capability::Atomics),
        has_cache_dic: has(Capability::CacheDic),
        has_cache_idc: has(Capability::CacheIdc),
        has_crc32: has(Capability::Crc32),
        has_evtstrm: has(Capability::Evtstrm),
        has_fphp: has(Capability::Fphp),
        has_gicv3: has(Capability::Gicv3),
        has_lrcpc: has(Capability::Lrcpc),
        has_pmuv3: has(Capability::Pmuv3),
        has_pmull: has(Capability::Pmull),
        has_sha1: has(Capability::Sha1),
        has_sha2: has(Capability::Sha2),
        has_tlb_range: has(Capability::TlbRange),
        ..CpuCap::NONE
    };
    vec![
        ConstItem { name: "PHYS_BASE", value: ConstValue::PhysAddr(platform.phys_base) },
        ConstItem { name: "PA_BITS", value: ConstValue::U8(core.pa_bits) },
        ConstItem { name: "VA_BITS", value: ConstValue::U8(platform.va_bits) },
        ConstItem {
            name: "COUNTER_FREQUENCY_HZ",
            value: ConstValue::U32(platform.counter_frequency_hz),
        },
        ConstItem { name: "PSCI_CONDUIT", value: ConstValue::PsciConduit(platform.psci_conduit) },
        ConstItem {
            name: "DMA_CACHE_ALIGNMENT",
            value: ConstValue::Usize(platform.dma_cache_alignment_bytes.unwrap_or(0) as usize),
        },
        ConstItem { name: "ASID_BITS", value: ConstValue::U8(core.asid_bits) },
        ConstItem { name: "ICACHE_LINE_BYTES", value: ConstValue::U32(core.icache_line_bytes) },
        ConstItem { name: "DCACHE_LINE_BYTES", value: ConstValue::U32(core.dcache_line_bytes) },
        ConstItem { name: "ICACHE_PIPT", value: ConstValue::Bool(core.icache_pipt) },
        ConstItem {
            name: "ICACHE_MAINTENANCE_STEP_BYTES",
            value: ConstValue::U32(core.icache_maintenance_step_bytes),
        },
        ConstItem {
            name: "DCACHE_MAINTENANCE_STEP_BYTES",
            value: ConstValue::U32(core.dcache_maintenance_step_bytes),
        },
        ConstItem { name: "CPU_CAP", value: ConstValue::CpuCap(Box::new(cpu_cap)) },
        ConstItem { name: "IRQCHIP", value: ConstValue::Irqchip(target.irqchip) },
    ]
}

fn core_constants(target: &TargetSpec, core: CoreGroup, scope: Scope) -> Vec<ConstItem> {
    if scope == Scope::Kernel {
        return boot_constants(target, core.parameters, |cap| target.has(core, cap));
    }
    // 多项能力可共用一个常量，任一项被选择即为 true；按名称排序输出。
    let mut flags: BTreeMap<&'static str, bool> = BTreeMap::new();
    for &capability in Capability::ALL {
        let def = capability_definition(capability);
        if def.status != Status::Implemented {
            continue;
        }
        let Some(name) = def.user.constant else {
            continue;
        };
        *flags.entry(name).or_default() |= target.has(core, capability);
    }
    flags
        .into_iter()
        .map(|(name, selected)| ConstItem { name, value: ConstValue::Bool(selected) })
        .collect()
}

fn core_rustflags(
    target: &TargetSpec,
    core: CoreGroup,
    scope: Scope,
) -> Result<Vec<String>, ConfigError> {
    let has = |capability| target.has(core, capability);
    // 用户 ABI 已启用 NEON。
    let codegen: Vec<_> =
        Codegen::available(scope, has).filter(|&choice| choice != Codegen::Neon).collect();
    if let Some(missing) = codegen
        .iter()
        .flat_map(|choice| choice.definition().requirements(&codegen))
        .find(|&capability| !has(capability))
    {
        return Err(ConfigError::MissingCapability(missing));
    }
    let capabilities = Capability::ALL.iter().copied().filter(|&capability| has(capability));
    image_rustflags(target.build, scope, &codegen, capabilities)
        .map_err(|name| ConfigError::TargetFeatureConflict(scope, name))
}

fn build_rustflags(build: BuildConfig) -> Vec<String> {
    let mut flags: Vec<_> = build.rustc_args.iter().map(|arg| (*arg).to_owned()).collect();
    flags.extend(build.linker_args.iter().map(|arg| format!("-Clink-arg={arg}")));
    flags
}

fn loader_rustflags(
    build: BuildConfig,
    codegen: &[Codegen],
    capabilities: &[Capability],
) -> Result<Vec<String>, ConfigError> {
    image_rustflags(build, Scope::Kernel, codegen, capabilities.iter().copied())
        .map_err(ConfigError::LoaderTargetFeatureConflict)
}

fn image_rustflags(
    build: BuildConfig,
    scope: Scope,
    codegen: &[Codegen],
    capabilities: impl Iterator<Item = Capability> + Clone,
) -> Result<Vec<String>, &'static str> {
    let strategy_features = codegen.iter().flat_map(|choice| choice.definition().target_features);
    let implementations = capabilities.map(|capability| {
        let def = capability_definition(capability);
        match scope {
            Scope::Kernel => def.kernel,
            Scope::User => def.user,
        }
    });
    let mandatory_features = implementations.clone().flat_map(|item| item.target_features);
    let mut features = BTreeMap::new();
    for &feature in strategy_features.chain(mandatory_features) {
        let (sign, name) = feature.split_at(1);
        if features.insert(name, sign).is_some_and(|previous| previous != sign) {
            return Err(name);
        }
    }
    let mut flags = build_rustflags(build);
    if !features.is_empty() {
        let features: Vec<_> =
            features.into_iter().map(|(name, sign)| format!("{sign}{name}")).collect();
        flags.push(format!("-Ctarget-feature={}", features.join(",")));
    }
    let linker_fixes: BTreeSet<_> =
        implementations.flat_map(|item| item.linker_fixes.iter().copied()).collect();
    flags.extend(linker_fixes.into_iter().map(|fix| format!("-Clink-arg=--fix-{fix}")));
    Ok(flags)
}

#[cfg(test)]
mod tests {
    use moa_sizes::Sizes;

    use super::{BuildPlan, ConstValue, core_constants, core_rustflags, loader_rustflags};
    use crate::{
        AARCH64, Capability, Codegen, ConfigError, CoreGroup, CoreParameters, Cpu, CpuModel,
        Parameter, Scope, TargetId, TargetSpec, TranslationMode,
    };

    const TWO_GROUP_CPUS: &[Cpu] =
        &[Cpu { mpidr_affinity: 0, core_group: 0 }, Cpu { mpidr_affinity: 1, core_group: 1 }];

    #[test]
    fn loader_flags_reject_a_conflict_with_a_mandatory_feature() {
        assert_eq!(
            loader_rustflags(AARCH64, &[Codegen::Bf16], &[Capability::Erratum2658417]),
            Err(ConfigError::LoaderTargetFeatureConflict("bf16"))
        );
    }

    #[test]
    fn inferred_codegen_checks_combined_instruction_sets() {
        let target = TargetId::QemuVirtCortexA76.spec();
        let core = CoreGroup {
            enable: &[Capability::Sve, Capability::Fphp, Capability::Asimdhp, Capability::I8mm],
            ..target.core_groups[0]
        };
        assert_eq!(
            core_rustflags(&target, core, Scope::User),
            Err(ConfigError::MissingCapability(Capability::Svei8mm))
        );
        let core = CoreGroup {
            enable: &[
                Capability::Sve,
                Capability::Fphp,
                Capability::Asimdhp,
                Capability::I8mm,
                Capability::Svei8mm,
            ],
            ..core
        };
        let flags = core_rustflags(&target, core, Scope::User).unwrap();
        assert!(flags.iter().any(|flag| flag == "-Ctarget-feature=+fp16,+i8mm,+sve"));
    }

    #[test]
    fn build_permission_rejects_unimplemented_page_layouts() {
        for (page_size, va_bits, unsupported) in [
            (16384, 48, Parameter::PageSize),
            (65536, 48, Parameter::PageSize),
            (4096, 39, Parameter::VaBits),
            (4096, 47, Parameter::VaBits),
            (16384, 39, Parameter::PageSize),
        ] {
            let mut target = TargetId::QemuVirtCortexA72.spec();
            target.parameters.page_size = page_size;
            target.parameters.va_bits = va_bits;
            // 草案结构仍合法，但不能据此生成构建参数。
            target.validate().unwrap();
            assert_eq!(
                BuildPlan::new(&target).unwrap_err(),
                ConfigError::UnimplementedParameter(unsupported)
            );
        }
    }

    #[test]
    fn build_permission_rejects_unimplemented_descriptor_modes() {
        const LPA2_CORES: &[CoreGroup] = &[CoreGroup {
            enable: &[Capability::Crc32, Capability::Lpa2],
            ..TargetId::QemuVirtCortexA72.spec().core_groups[0]
        }];
        for (mode, page_size) in [(TranslationMode::Lpa, 65536), (TranslationMode::Lpa2, 4096)] {
            let mut target = TargetId::QemuVirtCortexA72.spec();
            target.parameters.translation_mode = mode;
            target.parameters.page_size = page_size;
            if mode == TranslationMode::Lpa2 {
                target.core_groups = LPA2_CORES;
            }
            target.validate().unwrap();
            assert_eq!(
                BuildPlan::new(&target).unwrap_err(),
                ConfigError::UnimplementedParameter(Parameter::TranslationMode)
            );
        }
    }

    #[test]
    fn build_diagnostics_include_unimplemented_capabilities_in_other_groups() {
        const CORE_GROUPS: &[CoreGroup] = &[
            CoreGroup {
                enable: &[Capability::Crc32],
                ..TargetId::QemuVirtCortexA72.spec().core_groups[0]
            },
            CoreGroup {
                enable: &[Capability::Crc32, Capability::Dcpop],
                ..TargetId::QemuVirtCortexA76.spec().core_groups[0]
            },
        ];
        let mut target = TargetId::QemuVirtCortexA72.spec();
        target.enable = &[Capability::Gicv3];
        target.core_groups = CORE_GROUPS;
        target.cpus = TWO_GROUP_CPUS;
        target.validate().unwrap();
        assert!(target.unimplemented_capabilities().any(|entry| entry == (1, Capability::Dcpop)));
        assert_eq!(
            BuildPlan::new(&target).unwrap_err(),
            ConfigError::Unimplemented(Capability::Dcpop)
        );
    }

    #[test]
    fn heterogeneous_plan_outputs_follow_each_core_group() {
        const A72: CoreGroup = CoreGroup {
            enable: &[Capability::Aes, Capability::Sha1, Capability::Fphp],
            ..TargetId::QemuVirtCortexA72.spec().core_groups[0]
        };
        const CORE_GROUPS: &[CoreGroup] = &[A72, CoreGroup {
            model: CpuModel::CortexA76,
            parameters: CoreParameters {
                asid_bits: 8,
                dcache_line_bytes: u32::SZ_128,
                icache_maintenance_step_bytes: u32::SZ_32,
                dcache_maintenance_step_bytes: u32::SZ_128,
                ..A72.parameters
            },
            enable: &[
                Capability::Atomics,
                Capability::CacheDic,
                Capability::Evtstrm,
                Capability::Pmull,
                Capability::Sha2,
                Capability::Asimdhp,
                Capability::TlbRange,
            ],
        }];
        let mut target = TargetId::QemuVirtCortexA72.spec();
        target.enable = &[Capability::Gicv3, Capability::Crc32];
        target.core_groups = CORE_GROUPS;
        target.cpus = TWO_GROUP_CPUS;
        target.validate().unwrap();
        let [first, second] = *CORE_GROUPS else { panic!("expected two core groups") };
        let value = |core, name| constant(&target, core, Scope::Kernel, name).unwrap();
        let ConstValue::CpuCap(first_cap) = value(first, "CPU_CAP") else {
            panic!("expected a CpuCap for the first core group")
        };
        let ConstValue::CpuCap(second_cap) = value(second, "CPU_CAP") else {
            panic!("expected a CpuCap for the second core group")
        };
        assert!(first_cap.has_gicv3 && second_cap.has_gicv3);
        assert!(first_cap.has_crc32 && second_cap.has_crc32);
        assert!(first_cap.has_aes && !second_cap.has_aes);
        assert!(!first_cap.has_atomics && second_cap.has_atomics);
        assert!(!first_cap.has_cache_dic && second_cap.has_cache_dic);
        assert!(!first_cap.has_evtstrm && second_cap.has_evtstrm);
        assert!(!first_cap.has_pmull && second_cap.has_pmull);
        assert!(first_cap.has_sha1 && !second_cap.has_sha1);
        assert!(!first_cap.has_sha2 && second_cap.has_sha2);
        assert!(!first_cap.has_tlb_range && second_cap.has_tlb_range);
        // ASID 位宽按组生成。
        assert_eq!(value(first, "ASID_BITS"), ConstValue::U8(16));
        assert_eq!(value(second, "ASID_BITS"), ConstValue::U8(8));
        assert_eq!(value(first, "DCACHE_LINE_BYTES"), ConstValue::U32(u32::SZ_64));
        assert_eq!(value(second, "DCACHE_LINE_BYTES"), ConstValue::U32(u32::SZ_128));
        assert_eq!(value(second, "ICACHE_LINE_BYTES"), ConstValue::U32(u32::SZ_64));
        assert_eq!(value(second, "ICACHE_PIPT"), ConstValue::Bool(true));
        assert_eq!(value(first, "ICACHE_MAINTENANCE_STEP_BYTES"), ConstValue::U32(u32::SZ_64));
        assert_eq!(value(first, "DCACHE_MAINTENANCE_STEP_BYTES"), ConstValue::U32(u32::SZ_64));
        assert_eq!(value(second, "ICACHE_MAINTENANCE_STEP_BYTES"), ConstValue::U32(u32::SZ_32));
        assert_eq!(value(second, "DCACHE_MAINTENANCE_STEP_BYTES"), ConstValue::U32(u32::SZ_128));
        let plan = target.build_plan().unwrap();
        for (group, expected) in plan.core_groups().zip(["+crc", "+crc,+lse"]) {
            for scope in [Scope::Kernel, Scope::User] {
                let mut features = group
                    .rustflags(scope)
                    .iter()
                    .filter_map(|flag| flag.strip_prefix("-Ctarget-feature="));
                assert_eq!(features.next(), Some(expected));
                assert_eq!(features.next(), None);
            }
        }
    }

    fn constant(
        target: &TargetSpec,
        core: CoreGroup,
        scope: Scope,
        name: &str,
    ) -> Option<ConstValue> {
        core_constants(target, core, scope)
            .into_iter()
            .find(|item| item.name == name)
            .map(|item| item.value)
    }

    /// 按声明顺序取出配置 trait 中的关联常量名与类型。
    fn trait_constants(source: &str, name: &str) -> Vec<(String, String)> {
        let start = source.find(&format!("pub trait {name}")).unwrap();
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
    fn dma_alignment_is_emitted_for_kernel_only() {
        for target in TargetId::ALL.iter().map(|id| id.spec()) {
            let alignment = target.parameters.dma_cache_alignment_bytes.unwrap_or(0) as usize;
            for &core in target.core_groups {
                assert_eq!(
                    constant(&target, core, Scope::Kernel, "DMA_CACHE_ALIGNMENT"),
                    Some(ConstValue::Usize(alignment))
                );
                assert_eq!(constant(&target, core, Scope::User, "DMA_CACHE_ALIGNMENT"), None);
            }
        }
    }

    #[test]
    fn generated_kernel_constants_match_boot_config() {
        let boot =
            trait_constants(include_str!("../../../crates/moa_boot/src/config.rs"), "BootConfig");
        for target in TargetId::ALL.iter().map(|id| id.spec()) {
            for &core in target.core_groups {
                // 核对构建计划所提供常量的名称、类型与声明顺序。
                let generated: Vec<(String, String)> = core_constants(&target, core, Scope::Kernel)
                    .into_iter()
                    .map(|item| (item.name.to_owned(), item.value.ty().to_owned()))
                    .collect();
                assert_eq!(generated, boot, "{}", target.name);
                assert_eq!(
                    constant(&target, core, Scope::Kernel, "COUNTER_FREQUENCY_HZ"),
                    Some(ConstValue::U32(target.parameters.counter_frequency_hz)),
                    "{}",
                    target.name
                );
                assert_eq!(
                    constant(&target, core, Scope::Kernel, "PSCI_CONDUIT"),
                    Some(ConstValue::PsciConduit(target.parameters.psci_conduit)),
                    "{}",
                    target.name
                );
                assert_eq!(
                    constant(&target, core, Scope::Kernel, "IRQCHIP"),
                    Some(ConstValue::Irqchip(target.irqchip)),
                    "{}",
                    target.name
                );
                // moana_std 尚未声明配置 trait，用户侧不得生成常量。
                assert!(core_constants(&target, core, Scope::User).is_empty(), "{}", target.name);
            }
        }
    }

    #[test]
    fn cache_idc_is_emitted_per_kernel_core_group() {
        for target in TargetId::ALL.iter().map(|id| id.spec()) {
            for (index, &core) in target.core_groups.iter().enumerate() {
                let Some(ConstValue::CpuCap(cpu_cap)) =
                    constant(&target, core, Scope::Kernel, "CPU_CAP")
                else {
                    panic!("expected a CpuCap for {} core group {index}", target.name)
                };
                assert_eq!(
                    cpu_cap.has_cache_idc,
                    target.has(core, Capability::CacheIdc),
                    "{} core group {index}",
                    target.name
                );
                assert_eq!(constant(&target, core, Scope::User, "CPU_CAP"), None);
            }
        }
    }
}
