use moa_boot::{GicV2Config, IrqchipConfig, PsciConduit};
use moa_sizes::Sizes;
use moa_uapi::PhysAddr;

use super::a72::QEMU_GICD;
use crate::{
    AARCH64, Capability, Codegen, CoreGroup, CoreParameters, Cpu, CpuModel, TargetParameters,
    TargetSpec, TranslationMode,
};

/// 单簇、`GICv2` 的 `EL1` 基线草案。基础能力按 `QEMU` 10.2.1 寄存器及启动 `DTB` 核对。
/// `QEMU` 10.2.1 无固件、直接 `-kernel` 加载裸镜像的入口探针为 `EL1`。
pub(crate) const A53: TargetSpec = TargetSpec {
    name: "qemu-virt-cortex-a53",
    build: AARCH64,
    parameters: TargetParameters {
        phys_base: PhysAddr::from(0),
        va_bits: 48,
        page_size: u64::SZ_4K,
        translation_mode: TranslationMode::Standard,
        counter_frequency_hz: 62500000,
        psci_conduit: PsciConduit::Hvc,
        dma_cache_alignment_bytes: None,
    },
    irqchip: IrqchipConfig::GicV2(GicV2Config::new(QEMU_GICD, PhysAddr::from(0x0801_0000))),
    enable: &[],
    core_groups: &[CoreGroup {
        model: CpuModel::CortexA53,
        parameters: CoreParameters {
            asid_bits: 16,
            pa_bits: 40,
            sve_vl_bits: None,
            sme_svl_bits: None,
            icache_line_bytes: u32::SZ_64,
            dcache_line_bytes: u32::SZ_64,
            icache_pipt: false,
            icache_maintenance_step_bytes: u32::SZ_64,
            dcache_maintenance_step_bytes: u32::SZ_64,
        },
        enable: &[Capability::Crc32],
        kernel_codegen: &[Codegen::Crc],
        user_codegen: &[Codegen::Crc],
    }],
    cpus: &Cpu::sequential::<8>(),
};
