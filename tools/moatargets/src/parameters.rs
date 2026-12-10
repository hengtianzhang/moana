//! 平台级参数目录与取值规则。

use moa_boot::PsciConduit;
use moa_sizes::Sizes;
use moa_uapi::PhysAddr;

use crate::catalog::catalog;
use crate::{Capability, ConfigError, Scope};

/// 页表描述符模式。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TranslationMode {
    /// 普通描述符，`PA` 不超过 48 位。
    Standard,
    /// 64 `KiB` 页下的 52 位 `PA`。
    Lpa,
    /// 4/16 `KiB` 页下的扩展描述符。
    Lpa2,
}

impl TranslationMode {
    /// 参数目录中的取值文本。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Lpa => "lpa",
            Self::Lpa2 => "lpa2",
        }
    }
}

/// 部署目标中所有核心组共用的平台参数。
#[derive(Clone, Copy, Debug)]
pub struct TargetParameters {
    /// RAM 和 MMIO 窗口共用的板级物理基址。
    pub phys_base: PhysAddr,
    /// `TTBR0`/`TTBR1` 虚拟地址位宽。
    pub va_bits: u8,
    /// 基础页字节数。
    pub page_size: u64,
    /// 页表模式。
    pub translation_mode: TranslationMode,
    /// 系统计数器频率，`Hz`。
    pub counter_frequency_hz: u32,
    /// `PSCI` 调用通道。
    pub psci_conduit: PsciConduit,
    /// 目标支持的 `DMA` 路径所需的额外缓存隔离对齐，单位为字节。
    ///
    /// 无需额外隔离对齐时取 `None`；否则用 `Some` 声明覆盖所有路径的统一值。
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

/// 核心组参数，同一核心组内的核心共用；使用前仍须逐核核验。
#[derive(Clone, Copy, Debug)]
pub struct CoreParameters {
    /// `ASID` 的配置位宽，可小于硬件上限。
    pub asid_bits: u8,
    /// 输出物理地址位宽。
    pub pa_bits: u8,
    /// 非流式 `SVE` 向量长度，`bit`。
    pub sve_vl_bits: Option<u32>,
    /// `SME` 流式向量长度，`bit`。
    pub sme_svl_bits: Option<u32>,
    /// `CTR_EL0.IminLine` 表示的最小指令缓存行字节数。
    pub icache_line_bytes: u32,
    /// `CTR_EL0.DminLine` 表示的最小数据缓存行字节数。
    pub dcache_line_bytes: u32,
    /// L1 指令缓存采用物理索引和物理标记。
    pub icache_pipt: bool,
    /// `I`-`cache` 维护步长，`byte`。
    pub icache_maintenance_step_bytes: u32,
    /// `D`-`cache` 维护步长，`byte`。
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

/// 参数校验使用的值。目标配置通过具体类型声明各项参数。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ParameterValue {
    /// 非负整数。
    Number(u64),
    /// 枚举值。
    Text(&'static str),
}

/// 参数的单值约束；地址翻译等联合约束另行校验。
#[derive(Clone, Copy, Debug)]
pub struct ParameterRule {
    /// 参数名。
    pub name: &'static str,
    /// 使用该参数的作用侧。
    pub scopes: &'static [Scope],
    /// 使用该参数要求的能力。
    pub requires: &'static [Capability],
    /// 非空时，只允许这些值。
    pub allowed: &'static [ParameterValue],
    /// 数值下界。
    pub min: u64,
    /// 数值上界。
    pub max: u64,
    /// 数值步长。
    pub multiple: u64,
    /// 是否必须为二次幂。
    pub power_of_two: bool,
}

/// `translation-mode` 的全部取值，文本与 [`TranslationMode::as_str`] 一致。
const TRANSLATION_MODES: &[ParameterValue] = &[
    ParameterValue::Text(TranslationMode::Standard.as_str()),
    ParameterValue::Text(TranslationMode::Lpa.as_str()),
    ParameterValue::Text(TranslationMode::Lpa2.as_str()),
];

/// `psci-conduit` 的全部取值，文本与 [`PsciConduit::as_str`] 一致。
const PSCI_CONDUITS: &[ParameterValue] = &[
    ParameterValue::Text(PsciConduit::Smc.as_str()),
    ParameterValue::Text(PsciConduit::Hvc.as_str()),
];

catalog! {
    /// 平台级参数目录。
    pub enum Parameter;

    /// 条目的取值规则。
    fn rule -> ParameterRule;

    /// 固定非流式 `SVE` 向量长度，单位 `bit`，无默认值。`ZCR_EL1.LEN` = `value` / 128 - 1；
    /// 逐核检查实际有效长度，范围内的值不保证每个 `CPU` 都支持。令 `B`=`value`/8，
    /// `Z`/`P`/`FFR` 的寄存器数据为 32*`B` + 17*(`B`/8) 字节；另计 `FPCR`/`FPSR`、控制状态和对齐。
    /// 与 `SME` 的 `SVL` 独立，不自动生成编译器固定向量宽度参数。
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
    /// 固定 `SME` 流式向量长度，单位 `bit`，无默认值。`SMCR_EL1.LEN` = `value` / 128 - 1；
    /// 逐核确认该长度实际支持，不只比较最大值。`ZA` 数据为 (`value`/8)^2 字节：
    /// 256 `bit` 时为 1024 字节，2048 `bit` 时为 65536 字节；这不是完整任务上下文大小。
    /// 流式 `Z`/`P`、适用的 `FFR`、`FPCR`/`FPSR`、`SVCR`、`TPIDR2`、`FPMR`、
    /// `ZT0` 及对齐按所选能力另计。`SVL` 不要求等于 `SVE` 的 `VL`，也不自动启用非流式 `SVE`。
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
    /// 内核使用的 `ASID` 有效位宽，可小于硬件最大值；
    /// 逐核核验 `ID_AA64MMFR0_EL1.ASIDBits` 及 `TCR.AS`/`A1`。
    // ASID 分配器、TTBR 编码和 TLBI 操作数共用该常量，代数与索引分开；回卷/复用前完成跨核失效，
    // 覆盖离线 CPU 再上线。
    // 较小位宽减少分配表空间，但增加回卷及同步频率；分配表在初始化时建立，切换路径不扩容。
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
    /// 本目录覆盖模式的输出物理地址位宽，按 `PARange` 核验，并与 `page`-`size`、
    /// `translation`-`mode` 和 `TCR.IPS` 联合检查。
    // 内存、页表及设备映射必须落在可表达范围内，地址计算和对齐向上取整须检查溢出；
    // 较强硬件可采用已验证的较小模式。 该参数属于内核地址翻译，不作为普通用户可修改的 ABI。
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
    /// 固定虚拟地址位宽，本版约定 `TTBR0`/`TTBR1` 使用相同位宽；范围仅供初筛，合法 `TxSZ`、
    /// 起始层级和扩展要求须联合校验；Moana 构建计划固定使用 48 位 VA。
    // 52 位 VA 要求 features.va52；64 KiB 粒度核验 LVA，4 KiB/16 KiB 粒度结合 LPA2。
    // 较强硬件可使用较小的已验证布局。 用户指针仍遵守目标 ABI 的类型宽度，
    // 不能把本参数当作 Rust 指针位宽，也不能任意把高位当标签。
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
    /// `Stage`-1 基础页粒度，单位字节，不等同于块映射大小；核验对应 `TGran` 和页表实现。
    // 内核页表、分配器、直接映射、用户内存接口及 ELF 链接/装载布局使用同一值；较大粒度会改变碎片、
    // 页表占用和失效粒度。
    // 最终 ELF 的装载段地址、对齐与所选布局须相容，修改常量不会重写已有机器码。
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
    /// `standard`：常规 64 位页表描述符，`PA` 不超过 48 位。
    // lpa：64 KiB 粒度下的 LPA 地址编码，可使用 52 位 PA；不自动允许 52 位 VA，后者仍需 LVA 能力。
    // lpa2：4 KiB/16 KiB 粒度下的 LPA2 编码，要求已选择 features.lpa2，
    // 并按 TCR.DS 语义处理描述符与共享性。 模式是页表格式，不是 target-feature；pa-bits、
    // va-bits 和 page-size 必须通过联合校验，不能只检查各自取值范围。
    // 使用 52 位 VA 还须选择 features.va52。声明候选模式不表示当前内核已实现对应页表。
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
    /// 指令缓存最小行字节数。
IcacheLineBytes => ParameterRule {
                name: "icache-line-bytes",
                scopes: &[Scope::Kernel],
                ..Parameter::IcacheMaintenanceStepBytes.rule()
            },
    /// 数据缓存最小行字节数。
DcacheLineBytes => ParameterRule {
                name: "dcache-line-bytes",
                scopes: &[Scope::Kernel],
                ..Parameter::DcacheMaintenanceStepBytes.rule()
            },
    /// L1 指令缓存是否采用 PIPT。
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
    /// 按 `VA` 维护 `I`-`cache` 的固定步长。
    /// 不得大于任一可执行该维护路径的 `CPU` 的有效 `IminLine` 字节数；较小步长会重复维护，
    /// 不能据此推断缓冲区对齐。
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
    /// 按 `VA` 维护 `D`-`cache` 的固定步长。
    /// 不得大于任一可执行该维护路径的 `CPU` 的有效 `DminLine` 字节数；
    /// 范围和二次幂检查不替代逐核核验。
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
    /// 非一致 `DMA` 缓冲区的对齐及分配粒度，用于隔离无关脏数据，
    /// 须覆盖整个设备路径上的缓存行及写回粒度。
    // 按受支持的设备路径、互连及勘误确定隔离粒度；需要时必须声明覆盖全部路径的统一值。
    // 无需额外隔离对齐时取 None。CTR_EL0.CWG 为零表示未提供信息，
    // 须结合缓存拓扑和平台资料确定安全值，不能以最小扫描步长代替。
    // 软件防伪共享对齐另按布局评估；增加 DMA 对齐会增加内存占用，
    // 但不足的对齐可能在 invalidate 时丢弃无关数据。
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
    /// 固定系统计数器频率，单位 `Hz`，须非零并与 `CNTFRQ_EL0` 有效 32 位值及固件实际计时基准一致；
    /// 它不是 `CPU` 主频，也不随 `CPU` `DVFS` 自动变化。
    // 频率一致不代表计数值同步，还须核验跨核计数器、虚拟偏移及低功耗连续性；
    // AArch64 定时器频率覆盖属性为 clock-frequency。 预计算 tick/时间转换，明确取整、
    // 回卷和中间乘法溢出；deadline 取整不能提前触发要求的最早到期时间。
    // 用户直读 CNTVCT 的接口使用同一频率、偏移和勘误规避；
    // 只用内核时间服务的程序无需再次维护原始频率转换。
    // 不能根据不同 CPU 的读值悄悄改变固定基准，也不能用平台级常量掩盖错误的固件计时声明。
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
    /// `PSCI` 调用通道，由固件/设备树约定确定并核验；不通过试探另一种指令回退，
    /// `EL1` 使用 `HVC` 要求上层提供服务。
    // 实际使用 PSCI 的最终工程须将本参数设为必填；采用其他启动协议的平台级工程无需填写。
    // 本目录以 PSCI 0.2 及以上标准接口为基础，确认通道后核验 PSCI_VERSION；
    // PSCI_FEATURES 从 1.0 起提供。 CPU_ON/OFF、SYSTEM_RESET/OFF、低功耗服务按使用情况分别检查，
    // 版本号不代替服务能力，也不证明 SMCCC 缓解服务可用。 CPU_ON 成功只表示请求已接受，
    // 上线握手须有等待上界与失败处理；核对入口地址、亲和性、返回码及电源切换所需的缓存/状态恢复。
    // 固件调用耗时须纳入启动/电源操作预算，不能视为普通常量读取。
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
    /// 参数校验和宿主显示使用的统一视图；消费者仍可直接读取有类型的字段。
    ///
    /// 平台参数取自 `platform`，核心组参数取自 `core`。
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
