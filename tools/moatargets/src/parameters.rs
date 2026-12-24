//! Platform parameters and validation rules.

use moa_boot::PsciConduit;
use moa_sizes::Sizes;
use moa_uapi::PhysAddr;

use crate::catalog::catalog;
use crate::{Capability, ConfigError, Scope};

/// Page table descriptor mode.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TranslationMode {
    /// Standard descriptors for physical addresses up to 48 bits.
    Standard,
    /// 52-bit physical addresses with 64 KiB pages.
    Lpa,
    /// Extended descriptors for 4 or 16 KiB pages.
    Lpa2,
}

impl TranslationMode {
    /// Name used in the parameter catalog.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Lpa => "lpa",
            Self::Lpa2 => "lpa2",
        }
    }
}

/// Platform parameters shared by all core groups in the deployment target.
#[derive(Clone, Copy, Debug)]
pub struct TargetParameters {
    /// Shared board-level physical base for RAM and MMIO windows.
    pub phys_base: PhysAddr,
    /// `TTBR0`/`TTBR1` virtual address width.
    pub va_bits: u8,
    /// Number of bytes per base page.
    pub page_size: u64,
    /// Page table mode.
    pub translation_mode: TranslationMode,
    /// System counter frequency in Hz.
    pub counter_frequency_hz: u32,
    /// PSCI conduit.
    pub psci_conduit: PsciConduit,
    /// Additional cache isolation alignment required for DMA paths
    /// supported by the target, in bytes.
    ///
    /// Return `None` when no additional isolation alignment is required. Otherwise, use `Some` to
    /// declare a uniform value covering all paths.
    pub dma_cache_alignment_bytes: Option<u32>,
}

impl TargetParameters {
    pub(crate) fn check_boot_layout(self) -> Result<(), ConfigError> {
        if self.translation_mode != TranslationMode::Standard {
            return Err(ConfigError::UnimplementedParameter(Parameter::TranslationMode));
        }
        if self.page_size != u64::SZ_4K {
            return Err(ConfigError::UnimplementedParameter(Parameter::PageSize));
        }
        if self.va_bits != 48 {
            return Err(ConfigError::UnimplementedParameter(Parameter::VaBits));
        }
        Ok(())
    }
}

/// Core group parameters, shared among cores within the same group. Individual per-core validation
/// is still required prior to usage.
#[derive(Clone, Copy, Debug)]
pub struct CoreParameters {
    /// The width of `ASID` configuration can be less than the hardware maximum.
    pub asid_bits: u8,
    /// Output the width of physical address bits.
    pub pa_bits: u8,
    /// Non-pipelined `SVE` vector length, `bit`.
    pub sve_vl_bits: Option<u32>,
    /// `SME`: stream vector length, `bit`.
    pub sme_svl_bits: Option<u32>,
    /// The minimum instruction cache line size in bytes specified by `CTR_EL0.IminLine`.
    pub icache_line_bytes: u32,
    /// `CTR_EL0.DminLine` indicates the minimum data cache line size in bytes.
    pub dcache_line_bytes: u32,
    /// L1 instruction cache uses physical indexing and physical tagging.
    pub icache_pipt: bool,
    /// Instruction cache maintenance stride in bytes.
    pub icache_maintenance_step_bytes: u32,
    /// Data cache maintenance stride in bytes.
    pub dcache_maintenance_step_bytes: u32,
}

impl CoreParameters {
    pub(crate) const fn check_cache_steps(self) -> Result<(), ConfigError> {
        if self.icache_maintenance_step_bytes > self.icache_line_bytes {
            return Err(ConfigError::Parameter(Parameter::IcacheMaintenanceStepBytes));
        }
        if self.dcache_maintenance_step_bytes > self.dcache_line_bytes {
            return Err(ConfigError::Parameter(Parameter::DcacheMaintenanceStepBytes));
        }
        Ok(())
    }
}

/// Values used for parameter validation. The target configuration declares each
/// parameter through specific types.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ParameterValue {
    /// Non-negative integers.
    Number(u64),
    /// Enumeration values.
    Text(&'static str),
}

/// Single-value constraint on parameters. Joint constraints on address translation
/// are validated separately.
#[derive(Clone, Copy, Debug)]
pub struct ParameterRule {
    /// Parameter name.
    pub name: &'static str,
    /// Use this parameter for the action side.
    pub scopes: &'static [Scope],
    /// Requires the capability mandated by this parameter.
    pub requires: &'static [Capability],
    /// When non-empty, only these values are allowed.
    pub allowed: &'static [ParameterValue],
    /// Lower bound of the value.
    pub min: u64,
    /// Numerical upper bound.
    pub max: u64,
    /// Numerical step size.
    pub multiple: u64,
    /// Must be a power of two.
    pub power_of_two: bool,
}

/// All possible values of `translation-mode`, matching exactly with [`TranslationMode::as_str`].
const TRANSLATION_MODES: &[ParameterValue] = &[
    ParameterValue::Text(TranslationMode::Standard.as_str()),
    ParameterValue::Text(TranslationMode::Lpa.as_str()),
    ParameterValue::Text(TranslationMode::Lpa2.as_str()),
];

/// All possible values of `psci-conduit`, matching text exactly as defined in
/// [`PsciConduit::as_str`].
const PSCI_CONDUITS: &[ParameterValue] = &[
    ParameterValue::Text(PsciConduit::Smc.as_str()),
    ParameterValue::Text(PsciConduit::Hvc.as_str()),
];

catalog! {
    /// Platform parameter catalog.
    pub enum Parameter;

    /// Item value assignment rules.
    fn rule -> ParameterRule;

    /// Non-streaming SVE vector length in bits. No default applies.
    ///
    /// Set `ZCR_EL1.LEN` to `value / 128 - 1` and check the effective length on each CPU. For
    /// `B = value / 8`, saving Z, P and FFR takes `32 * B + 17 * (B / 8)` bytes. Budget separately
    /// for FPCR, FPSR, control state and alignment.
    ///
    /// This setting is independent of SME streaming length and does not fix
    /// the compiler's vector width.
SveVlBits => ParameterRule {
                name: "sve-vl-bits",
                scopes: &[Scope::Kernel, Scope::User],
                requires: &[Capability::Sve],
                allowed: &[],
                min: 128,
                max: 2048,
                multiple: 128,
                power_of_two: false,
            },
    /// SME streaming vector length in bits. No default applies.
    ///
    /// Set `SMCR_EL1.LEN` to `value / 128 - 1`. Check the exact length on every CPU. The maximum
    /// alone is insufficient. ZA occupies `(value / 8)^2` bytes, for example 1 KiB at 256 bits or
    /// 64 KiB at 2048 bits.
    ///
    /// Allow for alignment, streaming Z and P registers and, where applicable, FFR, FPCR, FPSR,
    /// SVCR, TPIDR2, FPMR and ZT0. This length may differ from the non-streaming SVE length.
    /// Selecting it does not enable SVE.
SmeSvlBits => ParameterRule {
                name: "sme-svl-bits",
                scopes: &[Scope::Kernel, Scope::User],
                requires: &[Capability::Sme],
                allowed: &[
                    ParameterValue::Number(128),
                    ParameterValue::Number(256),
                    ParameterValue::Number(512),
                    ParameterValue::Number(1024),
                    ParameterValue::Number(2048),
                ],
                min: 0,
                max: u64::MAX,
                multiple: 1,
                power_of_two: false,
            },
    /// ASID width used by the kernel. It may be smaller than the hardware maximum. Check
    /// `ID_AA64MMFR0_EL1.ASIDBits` and the AS and A1 fields of TCR on each core.
    ///
    /// Use the same width for allocation, TTBR encoding and TLBI operands. Keep the generation
    /// separate from the index. Before rollover or reuse, account for invalidation on all affected
    /// cores, including cores that come back online.
    ///
    /// A smaller width reduces table space but increases rollover and synchronization frequency.
    /// Allocate the table at startup so context switches never grow it.
AsidBits => ParameterRule {
                name: "asid-bits",
                scopes: &[Scope::Kernel],
                requires: &[],
                allowed: &[ParameterValue::Number(8), ParameterValue::Number(16)],
                min: 0,
                max: u64::MAX,
                multiple: 1,
                power_of_two: false,
            },
    /// This directory validates the output physical address bit width according to `PARange`, and
    /// jointly checks it with `page-size`, `translation-mode`, and `TCR.IPS`.
    // Memory, page table, and device mappings must reside within expressible ranges. Address
    // calculations and ceiling alignment must check for overflow. Hardware with stronger
    // capabilities may use a verified smaller mode. This parameter belongs to kernel address
    // translation and is not part of the ordinary user-modifiable ABI.
PaBits => ParameterRule {
                name: "pa-bits",
                scopes: &[Scope::Kernel],
                requires: &[],
                allowed: &[
                    ParameterValue::Number(32),
                    ParameterValue::Number(36),
                    ParameterValue::Number(40),
                    ParameterValue::Number(42),
                    ParameterValue::Number(44),
                    ParameterValue::Number(48),
                    ParameterValue::Number(52),
                ],
                min: 0,
                max: u64::MAX,
                multiple: 1,
                power_of_two: false,
            },
    /// Fixed virtual address bit width. In this version, `TTBR0`/`TTBR1` use the same bit width.
    /// The range is for initial screening only, and valid `TxSZ`, starting level, and extension
    /// requirements must be jointly validated. The Moana build plan uses a fixed 48-bit VA.
    // 52-bit VA requires features.va52; 64 KiB-granularity LVA validation, with 4 KiB/16
    // KiB-granularity combined with LPA2.
    // A strong hardware can use a smaller, verified layout. User pointers still adhere to the type
    // width defined by the target ABI, and this parameter should not be treated as a Rust pointer
    // bit width, nor can the high bits be arbitrarily interpreted as tags.
VaBits => ParameterRule {
                name: "va-bits",
                scopes: &[Scope::Kernel, Scope::User],
                requires: &[],
                allowed: &[],
                min: 16,
                max: 52,
                multiple: 1,
                power_of_two: false,
            },
    /// `Stage`-1 base page granularity, in bytes, not equivalent to block mapping size. Verify
    /// against `TGran` and page table implementation.
    // The kernel page table, allocator, direct mapping, user memory interface, and ELF
    // linking/loading layout use the same value. Larger granules affect fragmentation, page table
    // occupancy, and fault granularity.
    // The final ELF load segment address, alignment, and selected layout must be compatible.
    // Modifying constants will not rewrite existing machine code.
PageSize => ParameterRule {
                name: "page-size",
                scopes: &[Scope::Kernel, Scope::User],
                requires: &[],
                allowed: &[
                    ParameterValue::Number(u64::SZ_4K),
                    ParameterValue::Number(u64::SZ_16K),
                    ParameterValue::Number(u64::SZ_64K),
                ],
                min: 0,
                max: u64::MAX,
                multiple: 1,
                power_of_two: false,
            },
    /// `standard`: standard 64-bit page table entry, with `PA` not exceeding 48 bits.
    // LPA: Address encoding for LPA with 64 KiB granularity, supporting 52-bit physical addresses.
    // Does not automatically permit 52-bit virtual addresses, which still require LVA capability.
    // LPA2: LPA2 encoding with 4 KiB or 16 KiB granularity, requires features.lpa2 to be enabled,
    // and descriptor and shareability are interpreted according to TCR.DS semantics. Mode is page
    // table format, not a target feature. Pa-bits, va-bits, and page-size must be validated via
    // union checks, not individually within their respective ranges.
    // Using a 52-bit VA also requires selecting features.va52. Declaring a candidate mode does not
    // indicate that the current kernel implements the corresponding page table.
TranslationMode => ParameterRule {
                name: "translation-mode",
                scopes: &[Scope::Kernel],
                requires: &[],
                allowed: TRANSLATION_MODES,
                min: 0,
                max: u64::MAX,
                multiple: 1,
                power_of_two: false,
            },
    /// Minimum instruction cache line size in bytes.
IcacheLineBytes => ParameterRule {
                name: "icache-line-bytes",
                scopes: &[Scope::Kernel],
                ..Parameter::IcacheMaintenanceStepBytes.rule()
            },
    /// Minimum data cache line size in bytes.
DcacheLineBytes => ParameterRule {
                name: "dcache-line-bytes",
                scopes: &[Scope::Kernel],
                ..Parameter::DcacheMaintenanceStepBytes.rule()
            },
    /// Does the L1 instruction cache use PIPT?
IcachePipt => ParameterRule {
                name: "icache-pipt",
                scopes: &[Scope::Kernel],
                requires: &[Capability::CacheGeometry],
                allowed: &[],
                min: 0,
                max: 1,
                multiple: 1,
                power_of_two: false,
            },
    /// Maintain instruction cache with fixed stride according to `VA`. The stride must not exceed
    /// the effective `IminLine` in bytes on any CPU that can run this code. A smaller stride
    /// repeats maintenance and gives no information about buffer alignment.
IcacheMaintenanceStepBytes => ParameterRule {
                name: "icache-maintenance-step-bytes",
                scopes: &[Scope::Kernel, Scope::User],
                requires: &[Capability::CacheGeometry],
                allowed: &[],
                min: u64::SZ_4,
                max: u64::SZ_128K,
                multiple: 1,
                power_of_two: true,
            },
    /// Maintain the data cache with fixed stride according to `VA`. The stride must not exceed the
    /// effective `DminLine` in bytes on any CPU that can run this code. Check every core in
    /// addition to checking the range and power-of-two constraint.
DcacheMaintenanceStepBytes => ParameterRule {
                name: "dcache-maintenance-step-bytes",
                scopes: &[Scope::Kernel, Scope::User],
                requires: &[Capability::CacheGeometry],
                allowed: &[],
                min: u64::SZ_4,
                max: u64::SZ_128K,
                multiple: 1,
                power_of_two: true,
            },
    /// Alignment and allocation granularity for non-coherent DMA buffers. Isolate unrelated dirty
    /// data by covering cache lines and writeback granules along the entire device path.
    // Determine isolation granularity from the supported device paths, interconnects, and errata.
    // If necessary, declare a single value that covers all paths. Use None when no additional
    // isolation alignment is needed. A zero CTR_EL0.CWG supplies no information. Use the cache
    // topology and platform documentation to determine a safe value. The minimum scan stride is
    // insufficient. Evaluate alignment against false sharing separately for each software layout.
    // Greater DMA alignment costs memory. Insufficient alignment risks discarding unrelated data
    // during invalidation.
DmaCacheAlignmentBytes => ParameterRule {
                name: "dma-cache-alignment-bytes",
                scopes: &[Scope::Kernel, Scope::User],
                requires: &[],
                allowed: &[],
                min: u64::SZ_4,
                max: u64::SZ_4K,
                multiple: 1,
                power_of_two: true,
            },
    /// Fixed system counter frequency in `Hz`. It must be nonzero and match both the effective
    /// 32-bit value of `CNTFRQ_EL0` and the actual firmware time base. It is independent of the CPU
    /// clock rate and does not automatically track `DVFS`.
    // Even at the same frequency, counters may be out of sync. Check cross-core synchronization,
    // virtual offsets, and continuity in low-power states. The `AArch64` timer frequency override
    // property is clock-frequency. Precompute tick conversions and handle rounding, wraparound, and
    // intermediate multiplication overflow. Rounding must never cause a deadline to fire before the
    // earliest allowed time. Direct user access to CNTVCT must use the same frequency, offsets, and
    // errata workarounds. Programs using only kernel time services need no separate raw counter
    // conversion. Never silently change the fixed time base based on readings from different CPUs
    // or use a platform constant to hide an incorrect firmware frequency declaration.
CounterFrequencyHz => ParameterRule {
                name: "counter-frequency-hz",
                scopes: &[Scope::Kernel, Scope::User],
                requires: &[],
                allowed: &[],
                min: 1,
                max: u32::MAX as u64,
                multiple: 1,
                power_of_two: false,
            },
    /// Determine the PSCI conduit from the firmware or device tree and verify it. Never probe the
    /// other instruction as a fallback. Using `HVC` from EL1 requires a higher exception level to
    /// provide the service.
    // Projects that use PSCI must require this parameter. Platforms using another boot protocol can
    // omit it.
    // This catalog assumes PSCI 0.2 or later. Verify PSCI_VERSION after confirming the conduit.
    // PSCI_FEATURES is available from 1.0. Check CPU_ON/OFF, SYSTEM_RESET/OFF, and low-power
    // services individually as needed. The version guarantees neither service availability nor
    // SMCCC mitigation support. Success from CPU_ON means only that firmware accepted the request.
    // Bound the wait for the online handshake and handle failures. Check the entry address,
    // affinity, return codes, and any cache or state restoration required after power transitions.
    // Include firmware call latency in boot and power operation budgets. Do not assume that a
    // firmware call costs as little as a constant read.
PsciConduit => ParameterRule {
                name: "psci-conduit",
                scopes: &[Scope::Kernel],
                requires: &[],
                allowed: PSCI_CONDUITS,
                min: 0,
                max: u64::MAX,
                multiple: 1,
                power_of_two: false,
            },
}

impl Parameter {
    /// Parameter validation and host display using a unified view. Consumers can still directly
    /// read typed fields.
    ///
    /// Platform parameters are from `platform`, core group parameters are from `core`.
    pub fn value(self, platform: TargetParameters, core: CoreParameters) -> Option<ParameterValue> {
        let number = match self {
            Parameter::AsidBits => u64::from(core.asid_bits),
            Parameter::PaBits => u64::from(core.pa_bits),
            Parameter::VaBits => u64::from(platform.va_bits),
            Parameter::PageSize => platform.page_size,
            Parameter::CounterFrequencyHz => u64::from(platform.counter_frequency_hz),
            Parameter::SveVlBits => u64::from(core.sve_vl_bits?),
            Parameter::SmeSvlBits => u64::from(core.sme_svl_bits?),
            Parameter::IcacheLineBytes => u64::from(core.icache_line_bytes),
            Parameter::DcacheLineBytes => u64::from(core.dcache_line_bytes),
            Parameter::IcachePipt => u64::from(core.icache_pipt),
            Parameter::IcacheMaintenanceStepBytes => u64::from(core.icache_maintenance_step_bytes),
            Parameter::DcacheMaintenanceStepBytes => u64::from(core.dcache_maintenance_step_bytes),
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

    pub(crate) fn validate_value(self, value: ParameterValue) -> Result<(), ConfigError> {
        let rule = self.rule();
        if !rule.allowed.is_empty() && !rule.allowed.contains(&value) {
            return Err(ConfigError::Parameter(self));
        }
        if let ParameterValue::Number(number) = value
            && (number < rule.min
                || number > rule.max
                || !number.is_multiple_of(rule.multiple)
                || (rule.power_of_two && !number.is_power_of_two()))
        {
            return Err(ConfigError::Parameter(self));
        }
        Ok(())
    }
}
