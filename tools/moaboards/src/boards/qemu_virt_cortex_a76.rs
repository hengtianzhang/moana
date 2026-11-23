use moa_boot::PsciConduit;
use moa_sizes::Sizes;

use crate::board::Sealed;
use crate::{
    AARCH64, BoardId, BoardSpec, Build, Capability, Codegen, CoreGroup, CoreParameters, Cpu,
    Parameters, Qemu, QemuTopology, Range, Switch, TranslationMode, qemu,
};

/// 双插槽、每插槽双簇的 `TrustZone`/`EL2` 草案；显式选择 `CRC`/`LSE` 编译策略。
/// `QEMU` 10.2.1 无固件、直接 -`kernel` 加载裸镜像的入口探针仍为 `EL2`；
/// `secure`=`true` 不代表从 `EL3` 进入。
// QEMU 10.2.1 A76 r4p1：CTR.IDC=0，但 CLIDR.LoUU/LoUIS=0 提供有效 IDC；DIC=0。
#[derive(Debug)]
pub struct QemuVirtCortexA76;

impl Sealed for QemuVirtCortexA76 {}

impl BoardSpec for QemuVirtCortexA76 {
    const BUILD: Build = AARCH64;
    const CORE_GROUPS: &[CoreGroup] = &[CoreGroup {
        model: "cortex-a76",
        parameters: CoreParameters {
            asid_bits: 16,
            pa_bits: 40,
            sve_vl_bits: None,
            sme_svl_bits: None,
            icache_maintenance_step_bytes: u32::SZ_64,
            dcache_maintenance_step_bytes: u32::SZ_64,
        },
        enable: &[Capability::Crc32, Capability::Atomics, Capability::CacheIdc],
        kernel_codegen: &[Codegen::Crc, Codegen::Lse],
        user_codegen: &[Codegen::Crc, Codegen::Lse],
    }];
    const CPUS: &'static [Cpu] = &qemu::cpus::<16>(3);
    const ENABLE: &[Capability] = &[Capability::Gicv3];
    const ID: BoardId = BoardId::QemuVirtCortexA76;
    const KERNEL_LOAD_ADDRESS: Option<u64> = Some(qemu::KERNEL_LOAD_ADDRESS);
    const NAME: &'static str = "qemu-virt-cortex-a76";
    const PARAMETERS: Parameters = Parameters {
        va_bits: 48,
        page_size: u64::SZ_4K,
        translation_mode: TranslationMode::Standard,
        counter_frequency_hz: 62500000,
        psci_conduit: PsciConduit::Smc,
        dma_cache_alignment_bytes: None,
    };
    const QEMU: Option<Qemu> = Some(Qemu {
        executable: "qemu-system-aarch64",
        minimum_version: "10.2.0",
        machine: "virt-10.2",
        accelerator: "tcg",
        tcg_thread: "multi",
        gic_version: 3,
        secure: Switch::On,
        virtualization: Switch::On,
        highmem: Switch::On,
        its: Switch::Off,
        iommu: "none",
        cpus: Range { default: 8, min: 4, max: 16, step: 4 },
        memory_mib: Range {
            default: usize::SZ_4G / usize::SZ_1M,
            min: usize::SZ_1G / usize::SZ_1M,
            max: usize::SZ_16G / usize::SZ_1M,
            step: usize::SZ_1G / usize::SZ_1M,
        },
        topology: QemuTopology { sockets: 2, clusters_per_socket: 2, threads_per_core: 1 },
    });
}
