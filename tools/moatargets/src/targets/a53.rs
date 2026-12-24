use moa_boot::{GicV2Config, IrqchipConfig, PsciConduit};
use moa_sizes::Sizes;
use moa_uapi::PhysAddr;

use super::a72::QEMU_GICD;
use crate::{
    AARCH64, Capability, CoreGroup, CoreParameters, Cpu, CpuModel, TargetParameters, TargetSpec,
    TranslationMode,
};

// Processor table overrides QEMU's configurable core count limit.
const CPU_COUNT: usize = 8;

/// QEMU virt configuration with a single-cluster Cortex-A53 using `GICv2`.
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
    timer_intid: 27,
    pmu_intid: 23,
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
        enable: &[
            Capability::Evtstrm,
            Capability::Aes,
            Capability::Pmull,
            Capability::Sha1,
            Capability::Sha2,
            Capability::Crc32,
            Capability::Pmuv3,
        ],
    }],
    cpus: &Cpu::sequential::<CPU_COUNT>(),
};

/// Single-core Cortex-A53 configuration for QEMU virt.
pub(crate) const A53_UP: TargetSpec =
    TargetSpec { name: "qemu-virt-cortex-a53-up", cpus: &Cpu::sequential::<1>(), ..A53 };
