use moa_boot::PsciConduit;
use moa_sizes::Sizes;
use moa_uapi::PhysAddr;

use super::a72::qemu_gicv3;
use crate::{
    AARCH64, Capability, Codegen, CoreGroup, CoreParameters, Cpu, CpuModel, TargetParameters,
    TargetSpec, TranslationMode,
};

const CPU_COUNT: usize = 16;

/// QEMU virt 的 Cortex-A76 配置，启用 `GICv3`、CRC 和 LSE。
/// `CTR.IDC=0`，有效 IDC 由 `CLIDR.LoUU/LoUIS=0` 提供，`DIC=0`。
pub(crate) const A76: TargetSpec = TargetSpec {
    name: "qemu-virt-cortex-a76",
    build: AARCH64,
    parameters: TargetParameters {
        phys_base: PhysAddr::from(0),
        va_bits: 48,
        page_size: u64::SZ_4K,
        translation_mode: TranslationMode::Standard,
        counter_frequency_hz: 62500000,
        psci_conduit: PsciConduit::Smc,
        dma_cache_alignment_bytes: None,
    },
    irqchip: qemu_gicv3::<CPU_COUNT>(),
    timer_intid: 27,
    pmu_intid: 23,
    enable: &[Capability::Gicv3, Capability::GicPrioMasking, Capability::GicRelaxedSync],
    core_groups: &[CoreGroup {
        model: CpuModel::CortexA76,
        parameters: CoreParameters {
            asid_bits: 16,
            pa_bits: 40,
            sve_vl_bits: None,
            sme_svl_bits: None,
            icache_line_bytes: u32::SZ_64,
            dcache_line_bytes: u32::SZ_64,
            icache_pipt: true,
            icache_maintenance_step_bytes: u32::SZ_64,
            dcache_maintenance_step_bytes: u32::SZ_64,
        },
        enable: &[
            Capability::Evtstrm,
            Capability::Aes,
            Capability::Pmull,
            Capability::Sha1,
            Capability::Sha2,
            Capability::Crc32,
            Capability::Atomics,
            Capability::Fphp,
            Capability::Asimdhp,
            Capability::Asimdrdm,
            Capability::Lrcpc,
            Capability::Dcpop,
            Capability::Asimddp,
            Capability::CacheIdc,
            Capability::Cnp,
            Capability::Pan,
            Capability::Pmuv3,
            Capability::Ras,
            Capability::HwDbm,
            Capability::HwAf,
        ],
        kernel_codegen: &[Codegen::Crc, Codegen::Lse],
        user_codegen: &[Codegen::Crc, Codegen::Lse],
    }],
    cpus: &Cpu::sequential::<CPU_COUNT>(),
};

/// QEMU virt 的 Cortex-A76 基础配置，使用 `GICv3`。
pub(crate) const A76_NOCAP: TargetSpec = TargetSpec {
    name: "qemu-virt-cortex-a76-nocap",
    enable: &[Capability::Gicv3],
    core_groups: &[CoreGroup {
        enable: &[],
        kernel_codegen: &[],
        user_codegen: &[],
        ..A76.core_groups[0]
    }],
    ..A76
};
