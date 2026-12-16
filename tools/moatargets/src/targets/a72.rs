use moa_boot::{GicV3Config, IrqchipConfig, PsciConduit};
use moa_sizes::Sizes;
use moa_uapi::PhysAddr;

use crate::{
    AARCH64, Capability, Codegen, CoreGroup, CoreParameters, Cpu, CpuModel, TargetParameters,
    TargetSpec, TranslationMode,
};

pub(super) const QEMU_GICD: PhysAddr = PhysAddr::from(0x0800_0000);
const QEMU_GICR: PhysAddr = PhysAddr::from(0x080a_0000);

pub(super) const fn qemu_gicv3<const N: usize>() -> IrqchipConfig {
    IrqchipConfig::GicV3(GicV3Config::new(
        QEMU_GICD,
        &const { GicV3Config::contiguous_redistributors::<N>(QEMU_GICR) },
    ))
}

const CPU_COUNT: usize = 8;

/// QEMU virt 的 Cortex-A72 配置，使用 `GICv3`。
pub(crate) const A72: TargetSpec = TargetSpec {
    name: "qemu-virt-cortex-a72",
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
        model: CpuModel::CortexA72,
        parameters: CoreParameters {
            asid_bits: 16,
            pa_bits: 44,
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
            Capability::Pmuv3,
        ],
        kernel_codegen: &[Codegen::Crc],
        user_codegen: &[Codegen::Crc],
    }],
    cpus: &Cpu::sequential::<CPU_COUNT>(),
};
