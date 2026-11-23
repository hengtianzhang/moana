use moa_boot::PsciConduit;
use moa_sizes::Sizes;

use crate::board::Sealed;
use crate::{
    AARCH64, BoardId, BoardSpec, Build, Capability, Codegen, CoreGroup, CoreParameters, Cpu,
    Parameters, Qemu, QemuTopology, Range, Switch, TranslationMode, qemu,
};

/// 单簇、`GICv2` 的 `EL1` 基线草案；基础能力按 `QEMU` 10.2.1 寄存器及启动 `DTB` 核对。
/// `QEMU` 10.2.1 无固件、直接 -`kernel` 加载裸镜像的入口探针为 `EL1`。
#[derive(Debug)]
pub struct QemuVirtCortexA53;

impl QemuVirtCortexA53 {
    /// 与单核板型共用的核心组定义，核心数由各板型自行给出。
    pub(crate) const CORE: CoreGroup = CoreGroup {
        model: "cortex-a53",
        parameters: CoreParameters {
            asid_bits: 16,
            pa_bits: 40,
            sve_vl_bits: None,
            sme_svl_bits: None,
            icache_maintenance_step_bytes: u32::SZ_64,
            dcache_maintenance_step_bytes: u32::SZ_64,
        },
        enable: &[Capability::Crc32],
        kernel_codegen: &[Codegen::Crc],
        user_codegen: &[Codegen::Crc],
    };
}

impl Sealed for QemuVirtCortexA53 {}

impl BoardSpec for QemuVirtCortexA53 {
    const BUILD: Build = AARCH64;
    const CORE_GROUPS: &[CoreGroup] = &[Self::CORE];
    const CPUS: &'static [Cpu] = &qemu::cpus::<8>(2);
    const ENABLE: &[Capability] = &[];
    const ID: BoardId = BoardId::QemuVirtCortexA53;
    const KERNEL_LOAD_ADDRESS: Option<u64> = Some(qemu::KERNEL_LOAD_ADDRESS);
    const NAME: &'static str = "qemu-virt-cortex-a53";
    const PARAMETERS: Parameters = Parameters {
        va_bits: 48,
        page_size: u64::SZ_4K,
        translation_mode: TranslationMode::Standard,
        counter_frequency_hz: 62500000,
        psci_conduit: PsciConduit::Hvc,
        dma_cache_alignment_bytes: None,
    };
    const QEMU: Option<Qemu> = Some(Qemu {
        executable: "qemu-system-aarch64",
        minimum_version: "10.2.0",
        machine: "virt-10.2",
        accelerator: "tcg",
        tcg_thread: "multi",
        gic_version: 2,
        secure: Switch::Off,
        virtualization: Switch::Off,
        highmem: Switch::Off,
        its: Switch::Off,
        iommu: "none",
        cpus: Range { default: 2, min: 1, max: 8, step: 1 },
        memory_mib: Range {
            default: usize::SZ_512M / usize::SZ_1M,
            min: usize::SZ_256M / usize::SZ_1M,
            max: usize::SZ_2G / usize::SZ_1M,
            step: usize::SZ_256M / usize::SZ_1M,
        },
        topology: QemuTopology { sockets: 1, clusters_per_socket: 1, threads_per_core: 1 },
    });
}
