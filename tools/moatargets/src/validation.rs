//! Target combination constraints and configuration errors.

use core::{error, fmt};
use std::collections::BTreeSet;

use moa_boot::{FIRST_PPI, FIRST_SPI};
use moa_sizes::Sizes;

use crate::{
    Capability, CoreGroup, Parameter, Scope, TargetSpec, TranslationMode, capability_definition,
};

/// Reasons why platform-level configuration cannot be accepted.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConfigError {
    /// Invalid or missing parameter value.
    Parameter(Parameter),
    /// An enabled option depends on a disabled option.
    MissingCapability(Capability),
    /// Mutually exclusive capabilities were selected together.
    Conflict(Capability, Capability),
    /// The parameter specification is still pending.
    PendingParameters(Capability),
    /// Code support has not yet been implemented.
    Unimplemented(Capability),
    /// The catalog accepts the parameter value, but the target
    /// implementation does not yet support it.
    UnimplementedParameter(Parameter),
    /// Virtual timer's INTID is outside the GIC PPI range.
    InvalidTimerInterrupt,
    /// The PMU overflow interrupt falls outside the GIC PPI range or shares an
    /// INTID with the virtual timer.
    InvalidPmuInterrupt,
    /// The core group's compiler policy conflicts with mandatory instruction set flags.
    TargetFeatureConflict(Scope, &'static str),
    /// No core is assigned to run the loader.
    NoLoaderCpus,
    /// The loader references a processor that is not declared in the target.
    UnknownLoaderCpu(u64),
    /// The loader's compiler policy conflicts with mandatory instruction set flags.
    LoaderTargetFeatureConflict(&'static str),
    /// Incompatible translation mode, page granularity, and bit width.
    Translation,
    /// The processor list or core group is empty, or a group has no members.
    Cores,
    /// The processor references an undefined core group.
    InvalidCoreGroup(usize),
    /// MPIDR contains bits beyond those used for affinity.
    InvalidMpidr(u64),
    /// Multiple processors use the same MPIDR affinity.
    DuplicateMpidr(u64),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl error::Error for ConfigError {}

impl TargetSpec {
    /// Validate configuration structure, parameters, and dependencies. Prior to build, verify
    /// implementation state.
    ///
    /// # Errors
    ///
    /// Returns an error if the processor is not owned, parameter ranges are invalid, interrupt
    /// configurations are invalid, capability dependencies are invalid, or if a mutex or address
    /// translation combination is invalid.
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
