use moa_boot::{GicV3Config, IrqchipConfig, PsciConduit};
use moa_sizes::Sizes;
use moa_uapi::PhysAddr;

use crate::{
    AARCH64, Capability, CoreGroup, CoreParameters, Cpu, CpuModel, TargetParameters, TargetSpec,
    TranslationMode,
};

const CPUS: &[Cpu] = &[
    Cpu { mpidr_affinity: 0x000, core_group: 0 },
    Cpu { mpidr_affinity: 0x001, core_group: 0 },
    Cpu { mpidr_affinity: 0x002, core_group: 0 },
    Cpu { mpidr_affinity: 0x003, core_group: 0 },
    Cpu { mpidr_affinity: 0x100, core_group: 1 },
    Cpu { mpidr_affinity: 0x101, core_group: 1 },
];

/// Six-core configuration for the Rockchip RK3399.
/// See the [Linux device tree] for CPU topology, cache lines, `GICv3`, the PSCI conduit and timer
/// and PMU interrupts.
/// See the [TF-A platform definitions] for the system counter frequency.
/// The Cortex-A72 defaults to using a local BHB cleanup loop. If this core lacks CSV2, firmware
/// must provide `SMCCC` `ARCH_WORKAROUND_1` or indicate that this core is not affected by
/// Spectre-v2.
/// Without WA1, `ARCH_WORKAROUND_3` can be used to simultaneously mitigate Spectre-v2 and BHB.
/// The firmware for A72 must report Spectre-v4 protected via `SMCCC`, or provide
/// `ARCH_WORKAROUND_2`.
/// Cortex-A53 r0p3 and later revisions require firmware with patch 855873 applied at reset.
/// The [TF-A RK3399 build configuration] enables this workaround by default.
///
/// The [RK3399 GIC integration] exposes the secure register view to non-secure EL1. The loader
/// probes Group 0 privileges in the Linux fashion, and attempts to switch to a single secure state
/// if privileges are granted. When maintaining dual-secure state, use non-secure Group 1 to deliver
/// interrupts. The generic initialization resets the interrupt groups. Firmware must allow the
/// loader to take over regular interrupts.
///
/// [Linux device tree]: https://github.com/torvalds/linux/blob/v7.0/arch/arm64/boot/dts/rockchip/rk3399-base.dtsi
/// [RK3399 GIC integration]: https://github.com/torvalds/linux/blob/v7.0/drivers/irqchip/irq-gic-v3.c#L168-L190
/// [TF-A platform definitions]: https://github.com/ARM-software/arm-trusted-firmware/blob/master/plat/rockchip/rk3399/rk3399_def.h
/// [TF-A RK3399 build configuration]: https://github.com/ARM-software/arm-trusted-firmware/blob/master/plat/rockchip/rk3399/platform.mk
pub(crate) const RK3399: TargetSpec = TargetSpec {
    name: "rk3399",
    build: AARCH64,
    parameters: TargetParameters {
        phys_base: PhysAddr::from(0),
        va_bits: 48,
        page_size: u64::SZ_4K,
        translation_mode: TranslationMode::Standard,
        counter_frequency_hz: 24_000_000,
        psci_conduit: PsciConduit::Smc,
        // Use the conservative Linux arm64 allocation alignment for non-coherent DMA.
        dma_cache_alignment_bytes: Some(u32::SZ_128),
    },
    irqchip: IrqchipConfig::GicV3(GicV3Config::new(
        PhysAddr::from(0xfee0_0000),
        &GicV3Config::contiguous_redistributors::<{ CPUS.len() }>(PhysAddr::from(0xfef0_0000)),
    )),
    timer_intid: 27,
    pmu_intid: 23,
    enable: &[
        Capability::Gicv3,
        Capability::GicPrioMasking,
        Capability::GicRelaxedSync,
        Capability::ErratumRk3399Gic,
    ],
    core_groups: &[
        CoreGroup {
            model: CpuModel::CortexA53,
            parameters: CORE_PARAMETERS,
            enable: &[
                Capability::Evtstrm,
                Capability::Aes,
                Capability::Pmull,
                Capability::Sha1,
                Capability::Sha2,
                Capability::Crc32,
                Capability::Pmuv3,
                // The conservative coverage is still affected by revisions 843419 and 835769.
                Capability::Erratum843419,
                Capability::ErratumA53835769,
                Capability::MitigationV1,
                Capability::MitigationSls,
            ],
        },
        CoreGroup {
            model: CpuModel::CortexA72,
            parameters: CoreParameters { pa_bits: 44, icache_pipt: true, ..CORE_PARAMETERS },
            enable: &[
                Capability::Evtstrm,
                Capability::Aes,
                Capability::Pmull,
                Capability::Sha1,
                Capability::Sha2,
                Capability::Crc32,
                Capability::Pmuv3,
                Capability::MitigationV1,
                Capability::MitigationV2,
                Capability::MitigationV3a,
                Capability::MitigationV4,
                Capability::MitigationBhb,
                Capability::MitigationSls,
            ],
        },
    ],
    cpus: CPUS,
};

const CORE_PARAMETERS: CoreParameters = CoreParameters {
    asid_bits: 16,
    pa_bits: 40,
    sve_vl_bits: None,
    sme_svl_bits: None,
    icache_line_bytes: u32::SZ_64,
    dcache_line_bytes: u32::SZ_64,
    icache_pipt: false,
    icache_maintenance_step_bytes: u32::SZ_64,
    dcache_maintenance_step_bytes: u32::SZ_64,
};
