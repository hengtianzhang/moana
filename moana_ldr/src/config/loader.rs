// SPDX-License-Identifier: Apache-2.0
//! 加载器板型配置及其通用校验。

use moa_boot::{PhysRange, PsciConduit};
use moa_cpucap::CpuCap;
use moa_sizes::Sizes;

use super::cpu::{self, CpuMapEntry};
use super::irqchip::{self, IrqchipConfig, SpiRoute};
use super::memory::LoaderLayout;
use super::serial::SerialConfig;
use crate::head::pa_range;

/// 由加载器二进制程序实现的静态配置。
///
/// 加载器从 [`Self::SERIAL`] 和 [`Self::IRQCHIP`] 推导设备寄存器区间，
/// 这些区间须与 [`Self::LOADER_RAM`] 互不重叠。各设备使用同一虚实地址差，
/// 以 Device 属性映射到 RAM 恒等映射之后。1 GiB 块可能覆盖区间边缘的空洞，
/// 设备须经 Device 虚拟地址访问。
pub trait LoaderConfig {
    /// 启动日志使用的板型名称，由加载器二进制程序指定。
    const BOARDNAME: &'static str;

    /// 输出物理地址位宽。
    const PA_BITS: u8;

    /// 虚拟地址位宽。
    const VA_BITS: u8;

    /// 按虚拟地址维护指令缓存的步长，须为 4 字节至 128 KiB 之间的 2 的幂。
    const ICACHE_MAINTENANCE_STEP_BYTES: u32;

    /// 按虚拟地址维护数据缓存的步长，须为 4 字节至 128 KiB 之间的 2 的幂。
    const DCACHE_MAINTENANCE_STEP_BYTES: u32;

    /// 该加载器镜像的 CPU 能力配置。
    const CPU_CAP: CpuCap;

    /// 系统计数器的非零频率，单位为 `Hz`，须与 `CNTFRQ_EL0` 的 32 位频率值一致。
    const COUNTER_FREQUENCY_HZ: u64;

    /// 平台提供的 `PSCI` 调用通道，固件版本须高于 0.2。
    const PSCI_CONDUIT: PsciConduit;

    /// 每个启动核一条，须包含启动主核。表项下标是逻辑 CPU 编号。
    /// 各核的私有 RAM 区间不得重叠。
    /// 加载器的完整运行区间须位于启动主核的私有 RAM 内，交接时序见 [`moa_boot`]。
    const CPU_MAP: &'static [CpuMapEntry];

    /// 所有启动核的内核共同使用的物理 RAM，可包含多个不连续区间。
    /// 各区间须由 [`Self::LOADER_RAM`] 完整覆盖，且与私有 RAM 互不重叠。
    const SHARED_RAM: &'static [PhysRange];

    /// 启动时配置的 SPI 路由，每个 `INTID` 最多出现一次。
    /// 每条需要投递到内核的 SPI 在此指定目标核和触发方式。
    /// 加载器在各核的 [`moa_boot::BootInfo::spi_intids`] 中传递本核分配的 INTID。
    const SPI_ROUTES: &'static [SpiRoute];

    /// 板型提供的全部物理 RAM，可包含多个不连续区间。
    /// 须完整覆盖各核的私有 RAM 和 [`Self::SHARED_RAM`]。
    /// 加载器按 Normal 内存属性建立恒等映射。
    const LOADER_RAM: &'static [PhysRange];

    /// 加载器分配页表的物理 RAM，宜选在启动主核私有 RAM 的低地址处。
    /// 区间须位于启动主核的私有 RAM 内，按页对齐，并与加载器映像分开。
    const LOADER_ALLOC_RAM: PhysRange;

    /// 早期串口的硬件配置。
    /// 主核在 [`Self::early_init`] 返回后初始化串口，届时电源、时钟和引脚须已就绪。
    const SERIAL: SerialConfig;

    /// 中断控制器的硬件配置。
    /// 选择 `GICv3` 时须启用 `CPU_CAP.has_gicv3`。
    /// 从 `EL2` 启动该配置时，`ID_AA64PFR0_EL1.GIC` 须非零。
    const IRQCHIP: IrqchipConfig;

    /// 主核在串口和中断控制器的 MMIO 映射建立后、设备初始化前执行一次。
    /// 调用时本地 IRQ 已屏蔽，钩子执行期间须保持屏蔽。
    fn early_init() {}

    /// 主核在所有从核上线、配置 SPI 路由并解除本核异常屏蔽后执行一次。
    /// 此钩子可与从核的 [`Self::secondary_init`] 并行执行。
    fn late_init() {}

    /// 各从核在本地中断接口初始化、解除异常屏蔽并发布上线状态后执行一次。
    /// 多个从核可并发执行此钩子，主核可以同时配置 SPI 路由。
    fn secondary_init() {}
}

/// 由 `runtime_ldr` 在绑定板型时校验静态配置。
#[doc(hidden)]
pub const fn __validate<C: LoaderConfig>() {
    let _ = pa_range(C::PA_BITS);
    assert!(
        valid_cache_step(C::ICACHE_MAINTENANCE_STEP_BYTES),
        "ICACHE_MAINTENANCE_STEP_BYTES must be a power of two from 4 bytes to 128 KiB"
    );
    assert!(
        valid_cache_step(C::DCACHE_MAINTENANCE_STEP_BYTES),
        "DCACHE_MAINTENANCE_STEP_BYTES must be a power of two from 4 bytes to 128 KiB"
    );
    assert!(
        C::COUNTER_FREQUENCY_HZ != 0 && C::COUNTER_FREQUENCY_HZ <= u32::MAX as u64,
        "COUNTER_FREQUENCY_HZ must fit the nonzero 32-bit CNTFRQ_EL0 frequency"
    );

    cpu::validate::<C>();
    irqchip::validate::<C>();
    let _ = LoaderLayout::new::<C>();
}

const fn valid_cache_step(bytes: u32) -> bool {
    bytes.is_power_of_two() && bytes >= u32::SZ_4 && bytes <= u32::SZ_128K
}
