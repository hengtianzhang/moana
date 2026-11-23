use moa_sizes::Sizes;

use crate::board::Sealed;
use crate::{
    AARCH64, BoardId, BoardSpec, Build, Capability, Codegen, CoreGroup, CoreParameters, Cpu,
    Parameters, PsciConduit, Qemu, TranslationMode,
};

/// Rockchip RK3588 的八核配置。
///
/// 核心归属、`MPIDR`、缓存行和 `GICv3` 取自 Linux 7.0 的 `rk3588-base.dtsi`。
/// 实板的 [启动日志] 对应 Cortex-A55 r2p0 和 Cortex-A76 r4p0。
/// 用户态指令能力参考实板的 [lscpu 输出]，系统计数器和固件勘误参考 TF-A。
///
/// [启动日志]: https://github.com/ophub/fnnas/issues/515
/// [lscpu 输出]: https://github.com/ptitSeb/box64/issues/1792
#[derive(Debug)]
pub struct Rk3588;

impl Sealed for Rk3588 {}

impl BoardSpec for Rk3588 {
    const BUILD: Build = AARCH64;
    const CORE_GROUPS: &[CoreGroup] = &[
        CoreGroup {
            model: "cortex-a55",
            parameters: CoreParameters {
                asid_bits: 16,
                pa_bits: 40,
                sve_vl_bits: None,
                sme_svl_bits: None,
                icache_maintenance_step_bytes: Some(u32::SZ_64),
                dcache_maintenance_step_bytes: Some(u32::SZ_64),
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
                Capability::CacheGeometry,
                Capability::HwAf,
                Capability::Erratum1024718,
                Capability::Erratum1530923,
                Capability::Erratum2441007,
                Capability::MitigationV1,
            ],
            kernel_codegen: &[Codegen::Crc, Codegen::Lse],
            user_codegen: USER_CODEGEN,
        },
        CoreGroup {
            model: "cortex-a76",
            parameters: CoreParameters {
                asid_bits: 16,
                pa_bits: 40,
                sve_vl_bits: None,
                sme_svl_bits: None,
                icache_maintenance_step_bytes: Some(u32::SZ_64),
                dcache_maintenance_step_bytes: Some(u32::SZ_64),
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
                Capability::CacheGeometry,
                Capability::HwAf,
                // Linux 将 A76 的 3324349 归在 3194386 这组规避下。
                Capability::Erratum3194386,
                Capability::MitigationV1,
                Capability::MitigationV2,
                Capability::MitigationV4,
                Capability::MitigationBhb,
            ],
            kernel_codegen: &[Codegen::Crc, Codegen::Lse],
            user_codegen: USER_CODEGEN,
        },
    ];
    const CPUS: &'static [Cpu] = &[
        Cpu { mpidr_affinity: 0x000, core_group: 0 },
        Cpu { mpidr_affinity: 0x100, core_group: 0 },
        Cpu { mpidr_affinity: 0x200, core_group: 0 },
        Cpu { mpidr_affinity: 0x300, core_group: 0 },
        Cpu { mpidr_affinity: 0x400, core_group: 1 },
        Cpu { mpidr_affinity: 0x500, core_group: 1 },
        Cpu { mpidr_affinity: 0x600, core_group: 1 },
        Cpu { mpidr_affinity: 0x700, core_group: 1 },
    ];
    const ENABLE: &[Capability] = &[
        Capability::Gicv3,
        Capability::ErratumRockchipErratum3588001,
        Capability::ErratumCve202510263,
    ];
    const ID: BoardId = BoardId::Rk3588;
    const KERNEL_LOAD_ADDRESS: Option<u64> = None;
    const NAME: &'static str = "rk3588";
    const PARAMETERS: Parameters = Parameters {
        va_bits: 48,
        page_size: u64::SZ_4K,
        translation_mode: TranslationMode::Standard,
        counter_frequency_hz: 24_000_000,
        psci_conduit: PsciConduit::Smc,
        // 非一致 DMA 采用 Linux arm64 的保守分配对齐。
        dma_cache_alignment_bytes: Some(u32::SZ_128),
    };
    const QEMU: Option<Qemu> = None;
}

const USER_CODEGEN: &[Codegen] = &[
    Codegen::Aes,
    Codegen::Sha2,
    Codegen::Crc,
    Codegen::Lse,
    Codegen::Fp16,
    Codegen::Rdm,
    Codegen::Rcpc,
    Codegen::Dpb,
    Codegen::Dotprod,
];
