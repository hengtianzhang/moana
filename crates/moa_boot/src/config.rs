// SPDX-License-Identifier: Apache-2.0
//! 加载器与内核镜像共用的配置契约。

use moa_cpucap::CpuCap;
use moa_sizes::Sizes;
use moa_uapi::PhysAddr;

use crate::{IrqchipConfig, KernelBootStatus, PUD_SIZE, PsciConduit, Result};

/// `moatargets` 为启动镜像提供的编译期配置。
///
/// 内核按核心组取值。跨核心组执行的加载器按执行核取地址位宽、缓存行和步长的最小值，
/// I-cache 的 PIPT 属性和 CPU 能力取执行核的交集。
pub trait BootConfig {
    /// 板型 RAM 和 MMIO 共用的物理基址，须按 1 GiB 对齐且不高于任何使用区间的起点。
    const PHYS_BASE: PhysAddr;

    /// 输出物理地址位宽。
    const PA_BITS: u8;

    /// `TTBR0` 和 `TTBR1` 的虚拟地址位宽。
    const VA_BITS: u8;

    /// 系统计数器频率，单位为 Hz，须与本核 `CNTFRQ_EL0` 的非零 32 位值一致。
    const COUNTER_FREQUENCY_HZ: u32;

    /// 平台指定的 PSCI 调用通道，固件版本须至少为 0.2。
    const PSCI_CONDUIT: PsciConduit;

    /// 额外的 `DMA` 缓存隔离对齐，单位为字节；`0` 表示无需额外对齐。
    /// 非零值须为 4 至 4096 字节的 2 的幂，并覆盖设备路径上的缓存行及写回粒度。
    const DMA_CACHE_ALIGNMENT: usize;

    /// `ASID` 的配置位宽，取 8 或 16，且不得超过组内任一核心支持的位宽。
    const ASID_BITS: u8;

    /// 执行核 `CTR_EL0.IminLine` 表示的最小指令缓存行字节数。
    const ICACHE_LINE_BYTES: u32;

    /// 执行核 `CTR_EL0.DminLine` 表示的最小数据缓存行字节数。
    const DCACHE_LINE_BYTES: u32;

    /// 执行核的 L1 指令缓存均采用物理索引和物理标记。
    const ICACHE_PIPT: bool;

    /// 按虚拟地址维护指令缓存的步长，单位为字节，须不超过执行核的最小指令缓存行。
    const ICACHE_MAINTENANCE_STEP_BYTES: u32;

    /// 按虚拟地址维护数据缓存的步长，单位为字节，须不超过执行核的最小数据缓存行。
    const DCACHE_MAINTENANCE_STEP_BYTES: u32;

    /// 该镜像启用的 CPU 能力。
    const CPU_CAP: CpuCap;

    /// 板型共用的中断控制器类型和物理寄存器布局。
    /// `GICv3` 须启用 `CPU_CAP.has_gicv3`，重分发器区间按逻辑 CPU 编号排列。
    /// 从 `EL2` 启动时，`ID_AA64PFR0_EL1.GIC` 须非零。
    const IRQCHIP: IrqchipConfig;
}

/// 缓存维护步长须为 4 字节至 128 KiB 之间的 2 的幂。
const fn valid_cache_step(bytes: u32) -> bool {
    bytes.is_power_of_two() && bytes >= u32::SZ_4 && bytes <= u32::SZ_128K
}

/// 校验镜像的公共配置。
///
/// # Panics
///
/// 地址翻译、频率、DMA 对齐、缓存行或维护步长超出支持范围，
/// 或配置的 CPU 能力无法使用所选中断控制器时触发。
pub const fn validate_boot_config<C: BootConfig>() {
    let _ = pa_range(C::PA_BITS);
    assert!(C::VA_BITS == 48, "boot page tables require 48-bit VA");
    let pa_bits = if C::PA_BITS < C::VA_BITS { C::PA_BITS } else { C::VA_BITS };
    assert!(
        C::PHYS_BASE.value() < 1 << pa_bits
            && moa_align::is_aligned(C::PHYS_BASE.value(), PUD_SIZE),
        "PHYS_BASE must be a 1 GiB aligned physical address"
    );
    assert!(C::COUNTER_FREQUENCY_HZ != 0, "COUNTER_FREQUENCY_HZ must be nonzero");
    assert!(
        C::DMA_CACHE_ALIGNMENT == 0
            || (C::DMA_CACHE_ALIGNMENT.is_power_of_two()
                && C::DMA_CACHE_ALIGNMENT >= usize::SZ_4
                && C::DMA_CACHE_ALIGNMENT <= usize::SZ_4K),
        "DMA_CACHE_ALIGNMENT must be zero or a power of two from 4 bytes to 4 KiB"
    );
    assert!(matches!(C::ASID_BITS, 8 | 16), "ASID_BITS must be 8 or 16");
    assert!(valid_cache_step(C::ICACHE_LINE_BYTES), "invalid I-cache line size");
    assert!(valid_cache_step(C::DCACHE_LINE_BYTES), "invalid D-cache line size");
    assert!(
        valid_cache_step(C::ICACHE_MAINTENANCE_STEP_BYTES)
            && C::ICACHE_MAINTENANCE_STEP_BYTES <= C::ICACHE_LINE_BYTES,
        "invalid I-cache maintenance step"
    );
    assert!(
        valid_cache_step(C::DCACHE_MAINTENANCE_STEP_BYTES)
            && C::DCACHE_MAINTENANCE_STEP_BYTES <= C::DCACHE_LINE_BYTES,
        "invalid D-cache maintenance step"
    );
    assert!(
        !matches!(C::IRQCHIP, IrqchipConfig::GicV3(_)) || C::CPU_CAP.has_gicv3,
        "GICv3 requires CPU_CAP.has_gicv3"
    );
}

/// 读取本核通用计数器的硬件频率，单位为 Hz。
///
/// # Panics
///
/// 在非 `AArch64` 裸机目标上调用时触发。
#[inline(always)]
pub fn counter_frequency() -> u32 {
    core::cfg_select! {
        all(target_arch = "aarch64", target_os = "none") => {
            let hz: u32;
            // SAFETY: 启动代码在 EL1 读取本核系统计数器的频率。
            unsafe {
                core::arch::asm!(
                    "mrs {hz:x}, cntfrq_el0",
                    hz = out(reg) hz,
                    options(nomem, nostack, preserves_flags),
                );
            }
            hz
        }
        _ => unreachable!(),
    }
}

/// 核对读到的硬件频率与板型配置是否一致。
///
/// # Errors
/// 硬件频率与配置不符时返回 [`KernelBootStatus::COUNTER_FREQUENCY_MISMATCH`]。
#[inline]
pub const fn validate_counter_frequency<C: BootConfig>(actual: u32) -> Result<()> {
    if actual == C::COUNTER_FREQUENCY_HZ {
        Ok(())
    } else {
        Err(KernelBootStatus::COUNTER_FREQUENCY_MISMATCH)
    }
}

/// 将物理地址位宽编码为 `TCR_EL1.IPS`，启动页表最多使用 48 位。
///
/// # Panics
///
/// 位宽没有对应的架构编码时触发。
pub const fn pa_range(pa_bits: u8) -> u64 {
    match pa_bits {
        32 => 0,
        36 => 1,
        40 => 2,
        42 => 3,
        44 => 4,
        48 | 52 => 5,
        _ => panic!("unsupported output physical address width"),
    }
}
