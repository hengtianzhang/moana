//! 从经过校验的板型生成配置常量和编译选项。

use std::collections::{BTreeMap, BTreeSet};

use moa_sizes::Sizes;

use crate::{
    BoardId, BoardInfo, Build, Capability, Codegen, ConfigError, CoreGroup, Parameter,
    ParameterValue, Scope, Status, TranslationMode,
};

/// 配置常量的取值，类型与运行库配置 trait 中的声明一致。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConstValue {
    /// `bool`。
    Bool(bool),
    /// `u8`。
    U8(u8),
    /// `usize`。
    Usize(usize),
}

impl ConstValue {
    /// 对应的 Rust 类型名。
    pub const fn ty(self) -> &'static str {
        match self {
            Self::Bool(_) => "bool",
            Self::U8(_) => "u8",
            Self::Usize(_) => "usize",
        }
    }
}

/// 一个配置常量：生成工程据此写出 `impl Config` 中的 `const NAME: TYPE = VALUE;`。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ConstItem {
    /// 关联常量名。
    pub name: &'static str,
    /// 取值。
    pub value: ConstValue,
}

/// 构建计划中一个核心组的视图，对应一份内核镜像。调用者不能自行构造。
#[derive(Clone, Copy, Debug)]
pub struct CorePlan {
    board: BoardInfo,
    core: CoreGroup,
}

impl CorePlan {
    /// 返回所属 `board` 的配置副本。
    pub const fn board(self) -> BoardInfo {
        self.board
    }

    /// 返回该核心组的定义。
    pub const fn core(self) -> CoreGroup {
        self.core
    }

    /// 查询该核心组的最终能力集合。
    pub fn has(self, capability: Capability) -> bool {
        self.board.has(self.core, capability)
    }

    /// 该核心组此侧运行库配置 trait 应给出的全部常量；不包含任何板型标识。
    ///
    /// 数值参数在前，能力常量按名称排序在后。凡是已实现且声明了常量的能力都会输出，
    /// 未选择的取 `false`，因此配置 trait 不需要默认值，遗漏会在编译期暴露。
    pub fn constants(self, scope: Scope) -> Vec<ConstItem> {
        core_constants(&self.board, self.core, scope)
    }

    /// 该核心组仅对指定目标生效的 rustflags，宿主工具不继承。
    pub fn rustflags(self, scope: Scope) -> Vec<String> {
        core_rustflags(&self.board, self.core, scope)
    }
}

/// 通过完整校验的构建计划。调用者不能自行构造或修改。
#[derive(Clone, Copy, Debug)]
pub struct BuildPlan {
    board: BoardInfo,
}

impl BuildPlan {
    /// 返回所选 `board` 的配置副本。
    pub const fn board(self) -> BoardInfo {
        self.board
    }

    /// 各核心组的构建计划，顺序与 [`BoardInfo::core_groups`] 一致。
    pub fn cores(self) -> impl Iterator<Item = CorePlan> {
        let board = self.board;
        board.core_groups.iter().map(move |&core| CorePlan { board, core })
    }

    fn new(board: &BoardInfo) -> Result<Self, ConfigError> {
        board.validate()?;
        // Moana 固定采用普通描述符、4 KiB 基础页和 48 位 VA 的构建契约。
        // 目标侧的页表层级、启动 TCR 和地址布局须遵守同一契约。
        let parameters = board.parameters;
        if parameters.translation_mode != TranslationMode::Standard {
            return Err(ConfigError::UnimplementedParameter(Parameter::TranslationMode));
        }
        if parameters.page_size != u64::SZ_4K {
            return Err(ConfigError::UnimplementedParameter(Parameter::PageSize));
        }
        if parameters.va_bits != 48 {
            return Err(ConfigError::UnimplementedParameter(Parameter::VaBits));
        }
        if let Some((_, capability)) = board.unimplemented_capabilities().next() {
            return Err(ConfigError::Unimplemented(capability));
        }
        Ok(Self { board: *board })
    }
}

impl BoardId {
    /// 取得可执行计划；不会把草案能力静默忽略，也不会自动增加能力。
    /// 构建契约固定采用普通描述符、4 `KiB` 页和 48 位虚拟地址。
    ///
    /// # Errors
    /// 参数、依赖、互斥或实现状态不满足时返回原因。
    /// 未实现的能力及参数布局不能绕过检查进入计划。
    pub fn build_plan(self) -> Result<BuildPlan, ConfigError> {
        BuildPlan::new(&self.info())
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

/// 一份加载器镜像的目标、共同编译策略和已校验的构建参数。
#[derive(Debug)]
pub struct LoaderPlan {
    target: &'static str,
    common_codegen: Vec<Codegen>,
    capabilities: Vec<Capability>,
    rustflags: Vec<String>,
    icache_maintenance_step_bytes: u32,
    dcache_maintenance_step_bytes: u32,
}

impl LoaderPlan {
    /// 加载器使用的内核侧 Rust 目标。
    pub const fn target(&self) -> &'static str {
        self.target
    }

    /// 所有执行核心组共同选择的内核侧策略。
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

    /// 共用的 I-cache 维护步长，单位为字节。
    pub const fn icache_maintenance_step_bytes(&self) -> u32 {
        self.icache_maintenance_step_bytes
    }

    /// 共用的 D-cache 维护步长，单位为字节。
    pub const fn dcache_maintenance_step_bytes(&self) -> u32 {
        self.dcache_maintenance_step_bytes
    }
}

impl BoardInfo {
    /// 为指定处理器生成共用加载器计划，处理器用完整 MPIDR affinity 指定。
    ///
    /// 按执行组取内核编译策略交集，并合并这些组的强制编译和链接修复。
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
        let mut icache_step = u32::MAX;
        let mut dcache_step = u32::MAX;
        for group in &groups {
            let instruction = group.parameters.icache_maintenance_step_bytes;
            let data = group.parameters.dcache_maintenance_step_bytes;
            Parameter::IcacheMaintenanceStepBytes
                .validate_value(ParameterValue::Number(u64::from(instruction)))?;
            Parameter::DcacheMaintenanceStepBytes
                .validate_value(ParameterValue::Number(u64::from(data)))?;
            icache_step = icache_step.min(instruction);
            dcache_step = dcache_step.min(data);
        }
        let common_codegen: Vec<_> = Codegen::ALL
            .iter()
            .copied()
            .filter(|choice| {
                choice.definition().scopes.contains(&Scope::Kernel)
                    && groups.iter().all(|group| group.kernel_codegen.contains(choice))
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
        Ok(LoaderPlan {
            target: self.build.kernel.triple,
            common_codegen,
            capabilities,
            rustflags,
            icache_maintenance_step_bytes: icache_step,
            dcache_maintenance_step_bytes: dcache_step,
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
            let kernel = capability.definition().kernel;
            if (requirements.workarounds.contains(&capability)
                || !kernel.target_features.is_empty()
                || !kernel.linker_fixes.is_empty())
                && groups.iter().any(|&group| self.has_selected_capability(group, capability))
            {
                capabilities.push(capability);
                common.extend_from_slice(capability.definition().requires);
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
            common.extend_from_slice(capability.definition().requires);
            checked.push(capability);
        }
        for capability in checked {
            if !capabilities.contains(&capability) {
                capabilities.push(capability);
            }
        }
        for &capability in &capabilities {
            let definition = capability.definition();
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

fn core_constants(board: &BoardInfo, core: CoreGroup, scope: Scope) -> Vec<ConstItem> {
    let mut items = Vec::new();
    if scope == Scope::Kernel {
        items.push(ConstItem {
            name: "ASID_BITS",
            value: ConstValue::U8(core.parameters.asid_bits),
        });
        // 构建计划已校验对齐不超过 4096，转换不会失败；无需额外对齐时取 0。
        let alignment = board
            .parameters
            .dma_cache_alignment_bytes
            .map_or(0, |bytes| usize::try_from(bytes).unwrap_or(usize::MAX));
        items.push(ConstItem { name: "DMA_CACHE_ALIGNMENT", value: ConstValue::Usize(alignment) });
    }
    // 多项能力可共用一个常量，任一项被选择即为 true；按名称排序输出。
    let mut flags: BTreeMap<&'static str, bool> = BTreeMap::new();
    for &capability in Capability::ALL {
        let def = capability.definition();
        if def.status != Status::Implemented {
            continue;
        }
        let implementation = match scope {
            Scope::Kernel => def.kernel,
            Scope::User => def.user,
        };
        let Some(name) = implementation.constant else {
            continue;
        };
        *flags.entry(name).or_default() |= board.has(core, capability);
    }
    items.extend(
        flags
            .into_iter()
            .map(|(name, selected)| ConstItem { name, value: ConstValue::Bool(selected) }),
    );
    items
}

fn core_rustflags(board: &BoardInfo, core: CoreGroup, scope: Scope) -> Vec<String> {
    let mut flags = build_rustflags(board.build);
    let strategies = match scope {
        Scope::Kernel => core.kernel_codegen,
        Scope::User => core.user_codegen,
    };
    for strategy in strategies {
        let definition = strategy.definition();
        if !definition.target_features.is_empty() {
            flags.push(format!("-Ctarget-feature={}", definition.target_features.join(",")));
        }
    }
    flags
}

fn build_rustflags(build: Build) -> Vec<String> {
    let mut flags: Vec<_> = build.rustc_args.iter().map(|arg| (*arg).to_owned()).collect();
    flags.extend(build.linker_args.iter().map(|arg| format!("-Clink-arg={arg}")));
    flags
}

fn loader_rustflags(
    build: Build,
    codegen: &[Codegen],
    capabilities: &[Capability],
) -> Result<Vec<String>, ConfigError> {
    let strategy_features = codegen.iter().flat_map(|choice| choice.definition().target_features);
    let implementations = capabilities.iter().map(|capability| capability.definition().kernel);
    let mandatory_features = implementations.clone().flat_map(|item| item.target_features);
    let mut features = BTreeMap::new();
    for &feature in strategy_features.chain(mandatory_features) {
        let (sign, name) = feature.split_at(1);
        if features.insert(name, sign).is_some_and(|previous| previous != sign) {
            return Err(ConfigError::LoaderTargetFeatureConflict(name));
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
    use super::{BuildPlan, ConstValue, core_constants, core_rustflags, loader_rustflags};
    use crate::{
        AARCH64, BoardId, BoardInfo, Capability, Codegen, ConfigError, CoreGroup, CoreParameters,
        Cpu, Parameter, Scope, TranslationMode,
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
    fn build_permission_rejects_unimplemented_page_layouts() {
        for (page_size, va_bits, unsupported) in [
            (16384, 48, Parameter::PageSize),
            (65536, 48, Parameter::PageSize),
            (4096, 39, Parameter::VaBits),
            (4096, 47, Parameter::VaBits),
            (16384, 39, Parameter::PageSize),
        ] {
            let mut board = BoardId::QemuVirtCortexA72.info();
            board.parameters.page_size = page_size;
            board.parameters.va_bits = va_bits;
            // 草案结构仍合法，但不能据此生成构建参数。
            board.validate().unwrap();
            assert_eq!(
                BuildPlan::new(&board).unwrap_err(),
                ConfigError::UnimplementedParameter(unsupported)
            );
        }
    }

    #[test]
    fn build_permission_rejects_unimplemented_descriptor_modes() {
        const LPA2_CORES: &[CoreGroup] = &[CoreGroup {
            enable: &[Capability::Crc32, Capability::Lpa2],
            ..BoardId::QemuVirtCortexA72.info().core_groups[0]
        }];
        for (mode, page_size) in [(TranslationMode::Lpa, 65536), (TranslationMode::Lpa2, 4096)] {
            let mut board = BoardId::QemuVirtCortexA72.info();
            board.parameters.translation_mode = mode;
            board.parameters.page_size = page_size;
            if mode == TranslationMode::Lpa2 {
                board.core_groups = LPA2_CORES;
            }
            board.validate().unwrap();
            assert_eq!(
                BuildPlan::new(&board).unwrap_err(),
                ConfigError::UnimplementedParameter(Parameter::TranslationMode)
            );
        }
    }

    #[test]
    fn build_diagnostics_include_unimplemented_capabilities_in_other_groups() {
        const CORE_GROUPS: &[CoreGroup] =
            &[BoardId::QemuVirtCortexA72.info().core_groups[0], CoreGroup {
                enable: &[Capability::Crc32, Capability::Aes, Capability::Pmull],
                ..BoardId::QemuVirtCortexA72.info().core_groups[0]
            }];
        let mut board = BoardId::QemuVirtCortexA72.info();
        board.core_groups = CORE_GROUPS;
        board.cpus = TWO_GROUP_CPUS;
        board.qemu = None;
        board.validate().unwrap();
        assert!(board.unimplemented_capabilities().any(|entry| entry == (1, Capability::Aes)));
        assert_eq!(
            BuildPlan::new(&board).unwrap_err(),
            ConfigError::Unimplemented(Capability::CacheGeometry)
        );
    }

    #[test]
    fn heterogeneous_plan_outputs_follow_each_core_group() {
        const A72: CoreGroup = BoardId::QemuVirtCortexA72.info().core_groups[0];
        const CORE_GROUPS: &[CoreGroup] = &[A72, CoreGroup {
            model: "cortex-a76",
            parameters: CoreParameters { asid_bits: 8, ..A72.parameters },
            enable: &[Capability::Crc32, Capability::Atomics],
            kernel_codegen: &[Codegen::Crc, Codegen::Lse],
            user_codegen: &[Codegen::Crc],
        }];
        let mut board = BoardId::QemuVirtCortexA72.info();
        board.core_groups = CORE_GROUPS;
        board.cpus = TWO_GROUP_CPUS;
        board.qemu = None;
        board.validate().unwrap();
        let [first, second] = *CORE_GROUPS else { panic!("expected two core groups") };
        assert_eq!(first.model, "cortex-a72");
        assert_eq!(second.model, "cortex-a76");
        let value = |core, name| constant(&board, core, Scope::Kernel, name).unwrap();
        // 板级 Gicv3 两组都有；Atomics 只属于第二组，但第一组也要给出 false。
        for core in [first, second] {
            assert_eq!(value(core, "GICV3"), ConstValue::Bool(true));
        }
        assert_eq!(value(first, "ATOMICS"), ConstValue::Bool(false));
        assert_eq!(value(second, "ATOMICS"), ConstValue::Bool(true));
        // ASID 位宽按组生成。
        assert_eq!(value(first, "ASID_BITS"), ConstValue::U8(16));
        assert_eq!(value(second, "ASID_BITS"), ConstValue::U8(8));
        // 编译策略按组、按作用侧生成。
        assert!(
            !core_rustflags(&board, first, Scope::Kernel)
                .iter()
                .any(|flag| flag == "-Ctarget-feature=+lse")
        );
        assert!(
            core_rustflags(&board, second, Scope::Kernel)
                .iter()
                .any(|flag| flag == "-Ctarget-feature=+lse")
        );
        assert!(
            !core_rustflags(&board, second, Scope::User)
                .iter()
                .any(|flag| flag == "-Ctarget-feature=+lse")
        );
        assert_eq!(board.qemu_args(1, "512"), Err(ConfigError::NoQemu));
    }

    fn qemu_boards() -> impl Iterator<Item = BoardInfo> {
        BoardId::ALL.iter().map(|id| id.info()).filter(|board| board.qemu.is_some())
    }

    fn constant(
        board: &BoardInfo,
        core: CoreGroup,
        scope: Scope,
        name: &str,
    ) -> Option<ConstValue> {
        core_constants(board, core, scope)
            .into_iter()
            .find(|item| item.name == name)
            .map(|item| item.value)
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
    fn qemu_does_not_require_extra_dma_alignment() {
        for board in qemu_boards() {
            assert_eq!(board.parameters.dma_cache_alignment_bytes, None);
            for &core in board.core_groups {
                assert_eq!(
                    constant(&board, core, Scope::Kernel, "DMA_CACHE_ALIGNMENT"),
                    Some(ConstValue::Usize(0))
                );
                assert_eq!(constant(&board, core, Scope::User, "DMA_CACHE_ALIGNMENT"), None);
            }
        }
    }

    #[test]
    fn generated_constants_match_the_runtime_config_traits() {
        let kernel = trait_constants(include_str!("../../../moana/src/config.rs"), "Config");
        // 多内核下每个内核实例只管理一个核心，配置 trait 不声明 CPU 容量常量。
        assert!(!kernel.iter().any(|(name, _)| name.starts_with("CPUS")));
        for board in qemu_boards() {
            for &core in board.core_groups {
                // 生成清单与 trait 声明逐项一致：名称、类型和顺序都相同，不多也不少。
                let generated: Vec<(String, String)> = core_constants(&board, core, Scope::Kernel)
                    .into_iter()
                    .map(|item| (item.name.to_owned(), item.value.ty().to_owned()))
                    .collect();
                assert_eq!(generated, kernel, "{}", board.name);
                // moana_std 尚未声明配置 trait，用户侧不得生成常量。
                assert!(core_constants(&board, core, Scope::User).is_empty(), "{}", board.name);
            }
        }
    }

    #[test]
    fn only_a76_enables_effective_idc_and_no_board_enables_dic() {
        for board in qemu_boards() {
            for &core in board.core_groups {
                assert_eq!(
                    board.has(core, Capability::CacheIdc),
                    board.id == BoardId::QemuVirtCortexA76
                );
                assert!(!board.has(core, Capability::CacheDic));
                assert_eq!(
                    constant(&board, core, Scope::Kernel, "CACHE_IDC"),
                    Some(ConstValue::Bool(board.id == BoardId::QemuVirtCortexA76))
                );
                assert_eq!(constant(&board, core, Scope::User, "CACHE_IDC"), None);
            }
        }
    }
}
