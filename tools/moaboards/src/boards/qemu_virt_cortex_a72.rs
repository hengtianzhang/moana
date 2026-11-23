use moa_boot::PsciConduit;
use moa_sizes::Sizes;

use crate::board::Sealed;
use crate::{
    AARCH64, BoardId, BoardSpec, Build, Capability, Codegen, CoreGroup, CoreParameters, Cpu,
    Parameters, Qemu, QemuTopology, Range, Switch, TranslationMode, qemu,
};

/// 双簇、`GICv3` 的 `EL2` 入口草案，用于后续验证内核 `ERET` 到 `EL1`。
/// `QEMU` 10.2.1 无固件、直接 -`kernel` 加载裸镜像的入口探针为 `EL2`。
#[derive(Debug)]
pub struct QemuVirtCortexA72;

impl Sealed for QemuVirtCortexA72 {}

impl BoardSpec for QemuVirtCortexA72 {
    const BUILD: Build = AARCH64;
    const CORE_GROUPS: &[CoreGroup] = &[CoreGroup {
        model: "cortex-a72",
        parameters: CoreParameters {
            asid_bits: 16,
            pa_bits: 44,
            sve_vl_bits: None,
            sme_svl_bits: None,
            icache_maintenance_step_bytes: u32::SZ_64,
            dcache_maintenance_step_bytes: u32::SZ_64,
        },
        enable: &[Capability::Crc32],
        kernel_codegen: &[Codegen::Crc],
        user_codegen: &[Codegen::Crc],
    }];
    const CPUS: &'static [Cpu] = &qemu::cpus::<8>(3);
    const ENABLE: &[Capability] = &[Capability::Gicv3];
    const ID: BoardId = BoardId::QemuVirtCortexA72;
    const KERNEL_LOAD_ADDRESS: Option<u64> = Some(qemu::KERNEL_LOAD_ADDRESS);
    const NAME: &'static str = "qemu-virt-cortex-a72";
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
        secure: Switch::Off,
        virtualization: Switch::On,
        highmem: Switch::On,
        its: Switch::Off,
        iommu: "none",
        cpus: Range { default: 4, min: 2, max: 8, step: 2 },
        memory_mib: Range {
            default: usize::SZ_2G / usize::SZ_1M,
            min: usize::SZ_512M / usize::SZ_1M,
            max: usize::SZ_8G / usize::SZ_1M,
            step: usize::SZ_512M / usize::SZ_1M,
        },
        topology: QemuTopology { sockets: 1, clusters_per_socket: 2, threads_per_core: 1 },
    });
}
