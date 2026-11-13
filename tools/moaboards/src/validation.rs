//! 单值、联合约束与支持状态的校验。

use core::{error, fmt};

use crate::{
    BoardId, BoardInfo, Capability, Codegen, CoreGroup, CoreParameters, Parameter, ParameterValue,
    Parameters, Qemu, Scope, Status, Switch, TranslationMode,
};

/// 板级配置无法接受的原因。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConfigError {
    /// 参数取值不合法或缺失。
    Parameter(Parameter),
    /// 已选项依赖另一个未选项。
    MissingCapability(Capability),
    /// 不可同时选取的能力。
    Conflict(Capability, Capability),
    /// 参数方案尚未确定。
    PendingParameters(Capability),
    /// 支持代码尚未实现。
    Unimplemented(Capability),
    /// 参数取值在目录中合法，但目标实现尚不支持。
    UnimplementedParameter(Parameter),
    /// 代码生成策略用在错误的作用侧。
    CodegenScope(Codegen, Scope),
    /// 翻译模式、页粒度及位宽不相容。
    Translation,
    /// 核心组为空、组内核心数为零，或 `QEMU` 板型不是恰好一个核心组。
    Cores,
    /// `CPU` 数量、范围或拓扑不合法。
    CpuRange,
    /// 内存范围不合法。
    MemoryRange,
    /// 裸镜像加载地址不符合 `QEMU` `virt` 契约。
    LoadAddress,
    /// 板型没有 `QEMU` 配置。
    NoQemu,
    /// 运行 `CPU` 数超出 `board` 边界。
    RuntimeCpus(usize),
    /// 运行内存超出 `board` 边界，单位 `MiB`。
    RuntimeMemory(usize),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl error::Error for ConfigError {}

/// `QEMU` `virt` 的 `RAM` 起始物理地址。
const VIRT_RAM_BASE: u64 = 0x4000_0000;

/// `QEMU` `virt` 直接 -`kernel` 加载裸镜像的物理地址：`RAM` 起始之后 512 `KiB`。
const VIRT_KERNEL_LOAD_ADDRESS: u64 = VIRT_RAM_BASE + 0x8_0000;

/// 通过完整校验的构建计划。调用者不能自行构造或修改。
#[derive(Clone, Copy, Debug)]
pub struct BuildPlan {
    board: BoardInfo,
}

/// 构建计划中一个核心组的视图，对应一份内核镜像。调用者不能自行构造。
#[derive(Clone, Copy, Debug)]
pub struct CorePlan {
    board: BoardInfo,
    core: CoreGroup,
}

impl BuildPlan {
    /// 返回所选 `board` 的配置副本。
    pub const fn board(self) -> BoardInfo {
        self.board
    }

    /// 各核心组的构建计划，顺序与 [`BoardInfo::cores`] 一致。
    pub fn cores(self) -> impl Iterator<Item = CorePlan> {
        let board = self.board;
        board.cores.iter().map(move |&core| CorePlan { board, core })
    }

    fn new(board: &BoardInfo) -> Result<Self, ConfigError> {
        board.validate()?;
        // moana 的页表描述符、启动 TCR 和 mm::VA_BITS 当前使用固定布局。
        // 扩展可接受参数前，必须先实现对应的目标布局和构建接线。
        let parameters = board.parameters;
        if parameters.translation_mode != TranslationMode::Standard {
            return Err(ConfigError::UnimplementedParameter(Parameter::TranslationMode));
        }
        if parameters.page_size != 4096 {
            return Err(ConfigError::UnimplementedParameter(Parameter::PageSize));
        }
        if parameters.va_bits != 39 {
            return Err(ConfigError::UnimplementedParameter(Parameter::VaBits));
        }
        for &core in board.cores {
            for &capability in Capability::ALL {
                if board.has(core, capability)
                    && capability.definition().status != Status::Implemented
                {
                    return Err(ConfigError::Unimplemented(capability));
                }
            }
        }
        Ok(Self { board: *board })
    }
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
}

impl BoardId {
    /// 取得可执行计划；不会把草案能力静默忽略，也不会自动增加能力。
    /// 当前页表实现仅支持普通描述符、4 `KiB` 页和 39 位虚拟地址。
    ///
    /// # Errors
    /// 参数、依赖、互斥或实现状态不满足时返回原因。
    /// 未实现的能力及参数布局不能绕过检查进入计划。
    pub fn build_plan(self) -> Result<BuildPlan, ConfigError> {
        BuildPlan::new(&self.info())
    }
}

impl Parameter {
    /// 参数校验和宿主显示使用的统一视图；消费者仍可直接读取有类型的字段。
    ///
    /// 平台参数取自 `platform`，核心组参数取自 `core`。
    pub fn value(self, platform: Parameters, core: CoreParameters) -> Option<ParameterValue> {
        let number = match self {
            Parameter::AsidBits => u64::from(core.asid_bits),
            Parameter::PaBits => u64::from(core.pa_bits),
            Parameter::VaBits => u64::from(platform.va_bits),
            Parameter::PageSize => platform.page_size,
            Parameter::CounterFrequencyHz => platform.counter_frequency_hz,
            Parameter::SveVlBits => u64::from(core.sve_vl_bits?),
            Parameter::SmeSvlBits => u64::from(core.sme_svl_bits?),
            Parameter::IcacheMaintenanceStepBytes => u64::from(core.icache_maintenance_step_bytes?),
            Parameter::DcacheMaintenanceStepBytes => u64::from(core.dcache_maintenance_step_bytes?),
            Parameter::DmaCacheAlignmentBytes => u64::from(platform.dma_cache_alignment_bytes?),
            Parameter::TranslationMode => {
                return Some(ParameterValue::Text(platform.translation_mode.as_str()));
            },
            Parameter::PsciConduit => {
                return Some(ParameterValue::Text(platform.psci_conduit.as_str()));
            },
        };
        Some(ParameterValue::Number(number))
    }
}

impl BoardInfo {
    /// 查询核心组 `core` 的最终能力集合：板级选择、该组选择及两侧目标的强制要求之并。
    pub fn has(self, core: CoreGroup, capability: Capability) -> bool {
        self.enable.contains(&capability)
            || core.enable.contains(&capability)
            || self.build.kernel.requires.contains(&capability)
            || self.build.user.requires.contains(&capability)
    }

    /// 检查运行参数，不能越过 `board` 给出的范围及步长。
    ///
    /// # Errors
    /// 板型没有 `QEMU` 配置，或 `CPU` 数、内存超出范围时返回错误。
    pub fn validate_run(self, cpus: usize, memory_mib: usize) -> Result<(), ConfigError> {
        self.validate()?;
        let qemu = self.qemu.ok_or(ConfigError::NoQemu)?;
        qemu.check_run(cpus, memory_mib)
    }

    /// 校验配置结构，允许检查尚未实现的草案；不会据此授予构建许可。
    ///
    /// # Errors
    /// 核心组、参数范围、能力依赖、互斥、拓扑或地址翻译组合无效时返回错误。
    pub fn validate(self) -> Result<(), ConfigError> {
        if self.cores.is_empty() || self.cores.iter().any(|core| core.cores == 0) {
            return Err(ConfigError::Cores);
        }
        for &core in self.cores {
            self.validate_core(core)?;
        }
        self.check_environment()
    }

    fn validate_core(self, core: CoreGroup) -> Result<(), ConfigError> {
        for &parameter in Parameter::ALL {
            if let Some(value) = parameter.value(self.parameters, core.parameters) {
                check_parameter(parameter, value)?;
                self.require(core, parameter.rule().requires)?;
            }
        }
        for target in [self.build.kernel, self.build.user] {
            self.require_parameters(core, target.parameters)?;
        }
        for &capability in Capability::ALL {
            if !self.has(core, capability) {
                continue;
            }
            let definition = capability.definition();
            self.require(core, definition.requires)?;
            for &conflict in definition.conflicts {
                if self.has(core, conflict) {
                    return Err(ConfigError::Conflict(capability, conflict));
                }
            }
            self.require_parameters(core, definition.parameters)?;
            if definition.parameters_pending {
                return Err(ConfigError::PendingParameters(capability));
            }
        }
        self.check_codegen(core, core.kernel_codegen, Scope::Kernel)?;
        self.check_codegen(core, core.user_codegen, Scope::User)?;
        self.check_translation(core)
    }

    fn require(self, core: CoreGroup, capabilities: &[Capability]) -> Result<(), ConfigError> {
        for &capability in capabilities {
            if !self.has(core, capability) {
                return Err(ConfigError::MissingCapability(capability));
            }
        }
        Ok(())
    }

    fn require_parameters(
        self,
        core: CoreGroup,
        parameters: &[Parameter],
    ) -> Result<(), ConfigError> {
        for &parameter in parameters {
            if parameter.value(self.parameters, core.parameters).is_none() {
                return Err(ConfigError::Parameter(parameter));
            }
        }
        Ok(())
    }

    fn check_codegen(
        self,
        core: CoreGroup,
        choices: &[Codegen],
        scope: Scope,
    ) -> Result<(), ConfigError> {
        for &choice in choices {
            let definition = choice.definition();
            if !definition.scopes.contains(&scope) {
                return Err(ConfigError::CodegenScope(choice, scope));
            }
            self.require(core, definition.requires)?;
            // 这里只做显式策略校验；LLVM 隐含扩展必须在构建接线时继续核验。
            for condition in definition.requires_if {
                if choices.iter().any(|strategy| {
                    strategy
                        .definition()
                        .target_features
                        .iter()
                        .any(|flag| flag.strip_prefix('+') == Some(condition.target_feature))
                }) {
                    self.require(core, condition.requires)?;
                }
            }
        }
        Ok(())
    }

    fn check_translation(self, core: CoreGroup) -> Result<(), ConfigError> {
        let p = self.parameters;
        let pa_bits = core.parameters.pa_bits;
        match p.translation_mode {
            TranslationMode::Standard if pa_bits > 48 => return Err(ConfigError::Translation),
            TranslationMode::Lpa if p.page_size != 65536 => return Err(ConfigError::Translation),
            TranslationMode::Lpa2 => {
                if p.page_size == 65536 {
                    return Err(ConfigError::Translation);
                }
                self.require(core, &[Capability::Lpa2])?;
            },
            _ => {},
        }
        if p.va_bits > 48 {
            self.require(core, &[Capability::Va52])?;
            if p.page_size != 65536 && p.translation_mode != TranslationMode::Lpa2 {
                return Err(ConfigError::Translation);
            }
        }
        Ok(())
    }

    /// `QEMU` 环境约束：单一 `-cpu`、拓扑、`CPU` 与内存范围，以及 `virt` 的固定地址。
    fn check_environment(self) -> Result<(), ConfigError> {
        let Some(q) = self.qemu else {
            return Ok(());
        };
        // QEMU virt 只能指定一种 -cpu。
        let [core] = self.cores else {
            return Err(ConfigError::Cores);
        };
        let topology = q
            .topology
            .sockets
            .checked_mul(q.topology.clusters)
            .and_then(|n| n.checked_mul(q.topology.threads));
        let Some(factor) = topology.filter(|&n| n > 0) else {
            return Err(ConfigError::CpuRange);
        };
        if q.cpus.max > core.cores
            || q.cpus.min == 0
            || !q.cpus.contains(q.cpus.default)
            || !q.cpus.contains(q.cpus.max)
            || !q.cpus.min.is_multiple_of(factor)
            || (q.cpus.min != q.cpus.max && !q.cpus.step.is_multiple_of(factor))
            || (q.gic_version == 2 && q.cpus.max > 8)
        {
            return Err(ConfigError::CpuRange);
        }
        if q.memory_mib.min == 0
            || !q.memory_mib.contains(q.memory_mib.default)
            || !q.memory_mib.contains(q.memory_mib.max)
        {
            return Err(ConfigError::MemoryRange);
        }
        let ram_end = u64::try_from(q.memory_mib.max)
            .ok()
            .and_then(|mib| mib.checked_mul(1 << 20))
            .and_then(|bytes| bytes.checked_add(VIRT_RAM_BASE))
            .ok_or(ConfigError::MemoryRange)?;
        if ram_end > 1u64 << core.parameters.pa_bits
            || (q.highmem == Switch::Off && ram_end > 1u64 << 32)
        {
            return Err(ConfigError::MemoryRange);
        }
        if self.kernel_load_address != VIRT_KERNEL_LOAD_ADDRESS {
            return Err(ConfigError::LoadAddress);
        }
        Ok(())
    }
}

impl Qemu {
    /// 只检查运行参数是否落在本配置范围内；调用方须已完成板型校验。
    pub(crate) const fn check_run(self, cpus: usize, memory_mib: usize) -> Result<(), ConfigError> {
        if !self.cpus.contains(cpus) {
            return Err(ConfigError::RuntimeCpus(cpus));
        }
        if !self.memory_mib.contains(memory_mib) {
            return Err(ConfigError::RuntimeMemory(memory_mib));
        }
        Ok(())
    }
}

fn check_parameter(parameter: Parameter, value: ParameterValue) -> Result<(), ConfigError> {
    let rule = parameter.rule();
    if !rule.allowed.is_empty() && !rule.allowed.contains(&value) {
        return Err(ConfigError::Parameter(parameter));
    }
    if let ParameterValue::Number(number) = value
        && (number < rule.min
            || number > rule.max
            || !number.is_multiple_of(rule.multiple)
            || (rule.power_of_two && !number.is_power_of_two()))
    {
        return Err(ConfigError::Parameter(parameter));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        BoardId, BuildPlan, Capability, Codegen, ConfigError, CoreGroup, CoreParameters, CorePlan,
        Parameter, Scope, TranslationMode,
    };
    use crate::ConstValue;

    #[test]
    fn build_permission_rejects_unimplemented_page_layouts() {
        for (page_size, va_bits, unsupported) in [
            (16384, 39, Parameter::PageSize),
            (65536, 39, Parameter::PageSize),
            (4096, 48, Parameter::VaBits),
            (16384, 48, Parameter::PageSize),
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
            ..BoardId::QemuVirtCortexA72.info().cores[0]
        }];
        for (mode, page_size) in [(TranslationMode::Lpa, 65536), (TranslationMode::Lpa2, 4096)] {
            let mut board = BoardId::QemuVirtCortexA72.info();
            board.parameters.translation_mode = mode;
            board.parameters.page_size = page_size;
            if mode == TranslationMode::Lpa2 {
                board.cores = LPA2_CORES;
            }
            board.validate().unwrap();
            assert_eq!(
                BuildPlan::new(&board).unwrap_err(),
                ConfigError::UnimplementedParameter(Parameter::TranslationMode)
            );
        }
    }

    #[test]
    fn build_permission_rejects_unimplemented_capability_in_any_core_group() {
        const CORES: &[CoreGroup] = &[BoardId::QemuVirtCortexA72.info().cores[0], CoreGroup {
            enable: &[Capability::Crc32, Capability::Aes, Capability::Pmull],
            ..BoardId::QemuVirtCortexA72.info().cores[0]
        }];
        let mut board = BoardId::QemuVirtCortexA72.info();
        board.cores = CORES;
        board.qemu = None;
        board.validate().unwrap();
        assert!(matches!(BuildPlan::new(&board), Err(ConfigError::Unimplemented(_))));
    }

    #[test]
    fn heterogeneous_plan_outputs_follow_each_core_group() {
        const A72: CoreGroup = BoardId::QemuVirtCortexA72.info().cores[0];
        const CORES: &[CoreGroup] = &[CoreGroup { cores: 4, ..A72 }, CoreGroup {
            model: "cortex-a76",
            cores: 4,
            parameters: CoreParameters { asid_bits: 8, ..A72.parameters },
            enable: &[Capability::Crc32, Capability::Atomics],
            kernel_codegen: &[Codegen::Crc, Codegen::Lse],
            user_codegen: &[Codegen::Crc],
        }];
        let mut board = BoardId::QemuVirtCortexA72.info();
        board.cores = CORES;
        board.qemu = None;
        let plan = BuildPlan::new(&board).unwrap();
        let [first, second] = plan.cores().collect::<Vec<_>>()[..] else {
            panic!("expected two core plans");
        };
        assert_eq!(first.core().model, "cortex-a72");
        assert_eq!(second.core().model, "cortex-a76");
        let value = |core: CorePlan, name: &str| {
            core.constants(Scope::Kernel).into_iter().find(|item| item.name == name).unwrap().value
        };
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
        assert!(!first.rustflags(Scope::Kernel).iter().any(|flag| flag == "-Ctarget-feature=+lse"));
        assert!(second.rustflags(Scope::Kernel).iter().any(|flag| flag == "-Ctarget-feature=+lse"));
        assert!(!second.rustflags(Scope::User).iter().any(|flag| flag == "-Ctarget-feature=+lse"));
        assert_eq!(plan.qemu_args(1, "512"), Err(ConfigError::NoQemu));
    }
}
