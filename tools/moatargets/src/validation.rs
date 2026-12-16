//! 目标组合约束与配置错误。

use core::{error, fmt};
use std::collections::BTreeSet;

use moa_boot::{FIRST_PPI, FIRST_SPI};
use moa_sizes::Sizes;

use crate::{
    Capability, Codegen, CoreGroup, Parameter, Scope, TargetSpec, TranslationMode,
    capability_definition,
};

/// 平台级配置无法接受的原因。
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
    /// 虚拟定时器的 INTID 超出 GIC PPI 范围。
    InvalidTimerInterrupt,
    /// PMU 溢出中断超出 GIC PPI 范围，或与虚拟定时器共用 INTID。
    InvalidPmuInterrupt,
    /// 代码生成策略用在错误的作用侧。
    CodegenScope(Codegen, Scope),
    /// 加载器没有执行核心。
    NoLoaderCpus,
    /// 加载器引用了目标中未声明的处理器。
    UnknownLoaderCpu(u64),
    /// 并非所有执行加载器的核心组都选择了该编译策略。
    LoaderCodegenUnavailable(Codegen),
    /// 加载器的编译策略与强制指令开关冲突。
    LoaderTargetFeatureConflict(&'static str),
    /// 翻译模式、页粒度及位宽不相容。
    Translation,
    /// 处理器列表或核心组为空，或某组没有成员。
    Cores,
    /// 处理器引用了未声明的核心组。
    InvalidCoreGroup(usize),
    /// MPIDR 包含 affinity 之外的位。
    InvalidMpidr(u64),
    /// 多个处理器使用了相同的 MPIDR affinity。
    DuplicateMpidr(u64),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl error::Error for ConfigError {}

impl TargetSpec {
    /// 校验配置结构、参数及依赖。构建前另须核对实现状态。
    ///
    /// # Errors
    /// 处理器归属、参数范围、中断配置、能力依赖、互斥或地址翻译组合无效时返回错误。
    pub fn validate(self) -> Result<(), ConfigError> {
        self.validate_cpu_assignments()?;
        if !(FIRST_PPI..FIRST_SPI).contains(&usize::from(self.timer_intid)) {
            return Err(ConfigError::InvalidTimerInterrupt);
        }
        if !(FIRST_PPI..FIRST_SPI).contains(&usize::from(self.pmu_intid))
            || self.pmu_intid == self.timer_intid
        {
            return Err(ConfigError::InvalidPmuInterrupt);
        }
        for &core in self.core_groups {
            self.validate_core(core)?;
        }
        Ok(())
    }

    pub(crate) fn validate_cpu_assignments(self) -> Result<(), ConfigError> {
        const MPIDR_AFFINITY_MASK: u64 = 0x0000_00ff_00ff_ffff;

        if self.core_groups.is_empty() || self.cpus.is_empty() {
            return Err(ConfigError::Cores);
        }

        let mut mpidrs = BTreeSet::new();
        let mut group_used = vec![false; self.core_groups.len()];
        for cpu in self.cpus {
            if cpu.mpidr_affinity & !MPIDR_AFFINITY_MASK != 0 {
                return Err(ConfigError::InvalidMpidr(cpu.mpidr_affinity));
            }
            if !mpidrs.insert(cpu.mpidr_affinity) {
                return Err(ConfigError::DuplicateMpidr(cpu.mpidr_affinity));
            }
            let used = group_used
                .get_mut(cpu.core_group)
                .ok_or(ConfigError::InvalidCoreGroup(cpu.core_group))?;
            *used = true;
        }
        if group_used.contains(&false) {
            return Err(ConfigError::Cores);
        }
        Ok(())
    }

    fn validate_core(self, core: CoreGroup) -> Result<(), ConfigError> {
        for &parameter in Parameter::ALL {
            if let Some(value) = parameter.value(self.parameters, core.parameters) {
                parameter.validate_value(value)?;
                self.require(core, parameter.rule().requires)?;
            }
        }
        core.parameters.check_cache_steps()?;
        for &capability in Capability::ALL {
            if !self.has(core, capability) {
                continue;
            }
            let definition = capability_definition(capability);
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
            // 这里只做显式策略校验；LLVM 隐含扩展必须在构建接线时继续核验。
            if let Some(capability) =
                definition.requirements(choices).find(|&cap| !self.has(core, cap))
            {
                return Err(ConfigError::MissingCapability(capability));
            }
        }
        Ok(())
    }

    fn check_translation(self, core: CoreGroup) -> Result<(), ConfigError> {
        let p = self.parameters;
        let pa_bits = core.parameters.pa_bits;
        match p.translation_mode {
            TranslationMode::Standard if pa_bits > 48 => return Err(ConfigError::Translation),
            TranslationMode::Lpa if p.page_size != u64::SZ_64K => {
                return Err(ConfigError::Translation);
            },
            TranslationMode::Lpa2 => {
                if p.page_size == u64::SZ_64K {
                    return Err(ConfigError::Translation);
                }
                self.require(core, &[Capability::Lpa2])?;
            },
            _ => {},
        }
        if p.va_bits > 48 {
            self.require(core, &[Capability::Va52])?;
            if p.page_size != u64::SZ_64K && p.translation_mode != TranslationMode::Lpa2 {
                return Err(ConfigError::Translation);
            }
        }
        Ok(())
    }
}
