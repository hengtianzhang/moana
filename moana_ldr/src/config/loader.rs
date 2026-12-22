// SPDX-License-Identifier: Apache-2.0
//! 加载器板型配置及其通用校验。

use moa_boot::{BootConfig, validate_boot_config};
use moa_uapi::PhysRange;

use super::cpu::{self, CpuMapEntry};
use super::irqchip;
use super::its::{self, ItsConfig};
use super::memory::{BootResourceRam, LoaderLayout};
use super::serial::SerialConfig;

/// 由加载器二进制程序实现的静态配置。
///
/// 加载器从 [`Self::SERIAL`] 和 [`BootConfig::IRQCHIP`] 推导设备寄存器区间，
/// 这些区间须与 [`Self::LOADER_RAM`] 互不重叠。设备窗口使用 [`BootConfig::PHYS_BASE`]，
/// 以 Device 属性映射到 RAM 恒等映射之后。1 GiB 块可能覆盖区间边缘的空洞，
/// 设备须经 Device 虚拟地址访问。
pub trait LoaderConfig: BootConfig {
    /// 启动日志使用的板型名称，由加载器二进制程序指定。
    const BOARDNAME: &'static str;

    /// 每个启动核一条，须包含启动主核。表项下标是逻辑 CPU 编号。
    /// 使用 `GICv3` 时，表项下标须与 [`BootConfig::IRQCHIP`] 的重分发器一致。
    /// 每条配置同时指定该核的调度域数量和分配给它的 SPI。
    /// 各核的私有 RAM 区间不得重叠。
    /// 每个 SPI `INTID` 在整个表中最多出现一次。
    /// 加载器的完整运行区间须位于启动主核的私有 RAM 内，交接时序见 [`moa_boot`]。
    const CPU_MAP: &'static [CpuMapEntry];

    /// 所有启动核的内核共同使用的物理 RAM，可包含多个不连续区间。
    /// 各区间须由 [`Self::LOADER_RAM`] 完整覆盖，且与私有 RAM 互不重叠。
    const SHARED_RAM: &'static [PhysRange];

    /// 板型提供的全部物理 RAM，可包含多个不连续区间。
    /// 须覆盖各核的私有 RAM、[`Self::SHARED_RAM`] 和 [`BootResourceRam::ram`]。
    /// 加载器按 Normal 内存属性建立恒等映射。
    const LOADER_RAM: &'static [PhysRange];

    /// 加载器分配页表的物理 RAM，宜选在启动主核私有 RAM 的低地址处。
    /// 区间须位于启动主核的私有 RAM 内，按页对齐，并与加载器映像分开。
    const LOADER_ALLOC_RAM: PhysRange;

    /// 常驻启动资源区。
    const BOOT_RESOURCES: BootResourceRam = BootResourceRam::NONE;

    /// 早期串口的硬件配置。
    /// 主核在 [`Self::early_init`] 返回后初始化串口，届时电源、时钟和引脚须已就绪。
    const SERIAL: SerialConfig;

    /// ITS 拓扑和静态 MSI 路由。
    /// 硬件表从 [`Self::BOOT_RESOURCES`] 分配。
    const ITS: ItsConfig = ItsConfig::NONE;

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
    validate_boot_config::<C>();
    cpu::validate::<C>();
    irqchip::validate::<C>();
    its::validate::<C>();
    let _ = LoaderLayout::new::<C>();
}
