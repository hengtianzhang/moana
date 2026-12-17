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

/// Rockchip RK3399 的六核配置。
/// CPU 拓扑、缓存行、GICv3、PSCI 通道、定时器及 PMU 中断参考 [Linux 设备树]。
/// 系统计数器频率参考 [TF-A 平台定义]。
/// Cortex-A72 默认使用本地 BHB 清理循环。若本核无 CSV2，
/// 固件须提供 SMCCC `ARCH_WORKAROUND_1` 或报告本核不受 Spectre-v2 影响。
/// 缺少 WA1 时可以使用同时缓解 Spectre-v2 和 BHB 的 `ARCH_WORKAROUND_3`。
/// A72 的固件须通过 SMCCC 报告 Spectre-v4 已受保护，或提供 `ARCH_WORKAROUND_2`。
/// Cortex-A53 r0p3 及更新修订依赖固件在复位时应用 855873 规避。
/// [TF-A RK3399 构建配置]默认启用该规避。
///
/// [RK3399 的 GIC 集成]向非安全 EL1 暴露了安全寄存器视图。
/// 加载器按 Linux 的方式探测 Group 0 权限，有权限时尝试切到单安全状态。
/// 保持双安全状态时，使用非安全 Group 1 交付中断。
/// 通用初始化会重设中断分组，固件须允许加载器接管常规中断。
///
/// [Linux 设备树]: https://github.com/torvalds/linux/blob/v7.0/arch/arm64/boot/dts/rockchip/rk3399-base.dtsi
/// [RK3399 的 GIC 集成]: https://github.com/torvalds/linux/blob/v7.0/drivers/irqchip/irq-gic-v3.c#L168-L190
/// [TF-A 平台定义]: https://github.com/ARM-software/arm-trusted-firmware/blob/master/plat/rockchip/rk3399/rk3399_def.h
/// [TF-A RK3399 构建配置]: https://github.com/ARM-software/arm-trusted-firmware/blob/master/plat/rockchip/rk3399/platform.mk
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
        // 非一致 DMA 采用 Linux arm64 的保守分配对齐。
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
                // 保守覆盖仍受 843419 和 835769 影响的修订。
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
