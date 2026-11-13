//! 宿主板型定义中的数值和枚举。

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

/// 固件约定的 `PSCI` 调用方式。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PsciConduit {
    /// `SMC`。
    Smc,
    /// `HVC`。
    Hvc,
}

impl PsciConduit {
    /// 参数目录中的取值文本。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Smc => "smc",
            Self::Hvc => "hvc",
        }
    }
}

/// 目标侧平台参数，全板共用；使用前仍须核验每个 CPU 的硬件与固件契约。
#[derive(Clone, Copy, Debug)]
pub struct Parameters {
    /// `TTBR0`/`TTBR1` 虚拟地址位宽。
    pub va_bits: u8,
    /// 基础页字节数。
    pub page_size: u64,
    /// 页表模式。
    pub translation_mode: TranslationMode,
    /// 系统计数器频率，`Hz`。
    pub counter_frequency_hz: u64,
    /// `PSCI` 调用通道。
    pub psci_conduit: PsciConduit,
    /// 非一致 `DMA` 缓冲区对齐，`byte`。
    pub dma_cache_alignment_bytes: Option<u32>,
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
    /// `I`-`cache` 维护步长，`byte`。
    pub icache_maintenance_step_bytes: Option<u32>,
    /// `D`-`cache` 维护步长，`byte`。
    pub dcache_maintenance_step_bytes: Option<u32>,
}
