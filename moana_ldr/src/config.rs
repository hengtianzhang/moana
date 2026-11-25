// SPDX-License-Identifier: Apache-2.0
//! 加载器的编译期配置。

use moa_boot::PsciConduit;
use moa_uapi::{IrqTrigger, PhysAddr};

/// 左闭右开的物理地址区间。
#[derive(Clone, Copy, Debug)]
pub struct PhysRange {
    /// 起始物理地址，包含。
    pub start: PhysAddr,
    /// 结束物理地址，不包含。
    pub end: PhysAddr,
}

/// 一个启动核心及其专属资源。
#[derive(Clone, Copy, Debug)]
pub struct CpuMapEntry {
    /// `MPIDR_EL1` 中 `Aff3` 至 `Aff0` 的位，保留其寄存器位置。
    pub mpidr_affinity: u64,
    /// 对应的内核配置组。
    pub core_group: usize,
    /// 分配给本核的私有 RAM。
    pub ram: &'static [PhysRange],
    /// 分配给本核的设备 MMIO。
    pub devices: &'static [PhysRange],
}

/// 多个内核可映射的同一物理内存区间。
#[derive(Clone, Copy, Debug)]
pub struct SharedRam {
    /// 共享 RAM 范围。
    pub range: PhysRange,
    /// 可映射该范围的核心，编码与 [`CpuMapEntry::mpidr_affinity`] 相同。
    pub cpu_affinities: &'static [u64],
}

/// 单个共享外设中断（SPI）的静态路由。
#[derive(Clone, Copy, Debug)]
pub struct SpiRoute {
    /// GIC 的实际中断号（INTID）。
    pub intid: u32,
    /// 目标核心，编码与 [`CpuMapEntry::mpidr_affinity`] 相同。
    pub target_mpidr_affinity: u64,
    /// GIC 输入的触发方式。
    pub trigger: IrqTrigger,
}

/// 加载器早期串口的轮询输出接口。
pub trait EarlySerial: Sync {
    /// 初始化设备并保存寄存器虚拟基址。
    /// 此步骤在 Rust panic 输出可用前运行，满足启动前提时实现须正常返回。
    ///
    /// # Safety
    /// 须在启动主核进入 Rust 后调用。设备须已建立有效的 Device 映射，
    /// 电源、复位、时钟和引脚须就绪。调用期间须独占设备。
    unsafe fn init(&self);

    /// 向串口写入字节。
    ///
    /// # Safety
    /// 初始化须已完成并对调用核可见。调用期间须保持 Device 映射有效，并独占设备。
    unsafe fn write_bytes(&self, bytes: &[u8]);
}

/// 由加载器二进制程序提供的中断控制器初始化接口。
pub trait EarlyIrqchip: Sync {
    /// 启动核执行一次，初始化 Distributor，保持各条 SPI 禁用。
    ///
    /// # Safety
    /// 设备寄存器须已有有效的 Device 映射，调用期间须独占控制器并屏蔽本地 IRQ。
    unsafe fn init_global(&self);

    /// 每个核在本核初始化中断接口。GICv2 在此读取并记录本核的硬件目标掩码。
    ///
    /// # Safety
    /// 全局初始化须已完成并对本核可见，调用时本地 IRQ 须屏蔽。
    /// `mpidr_affinity` 须是当前核的 affinity。
    unsafe fn init_cpu(&self, mpidr_affinity: u64);

    /// 启动核配置 SPI 的目标与触发方式，各条 SPI 保持禁用。
    /// 对需要登记硬件目标的控制器，目标核须先完成本地初始化。
    ///
    /// # Safety
    /// 全局初始化须已完成，已登记的本地初始化结果须对启动核可见。
    /// 调用期间须独占 Distributor，设备映射须保持有效。
    unsafe fn init_spi_routes(&self, routes: &[SpiRoute]);
}

/// 由加载器二进制程序实现的静态配置。
pub trait LdrConfig {
    /// 启动日志使用的板型名称，由加载器二进制程序指定。
    const BOARDNAME: &'static str;

    /// 输出物理地址位宽。
    const PA_BITS: u8;

    /// 虚拟地址位宽。
    const VA_BITS: u8;

    /// 按虚拟地址维护指令缓存的步长，单位为字节。
    const ICACHE_MAINTENANCE_STEP_BYTES: u32;

    /// 按虚拟地址维护数据缓存的步长，单位为字节。
    const DCACHE_MAINTENANCE_STEP_BYTES: u32;

    /// 参与启动的核心均可执行 `CRC32` 指令。
    const HAS_CRC32: bool;

    /// 平台提供 `GICv3` 系统寄存器接口。
    /// 为 `true` 且从 `EL2` 启动时，CPU 的 `ID_AA64PFR0_EL1.GIC` 字段须非零。
    const HAS_GICV3: bool;

    /// 系统计数器的频率，单位为 `Hz`。
    const COUNTER_FREQUENCY_HZ: u64;

    /// 平台提供的 `PSCI` 0.2 或更新版本的调用通道。
    const PSCI_CONDUIT: PsciConduit;

    /// 每个启动核一条，须包含启动主核。表项下标是逻辑 CPU 编号。
    /// 各核的私有 RAM 区间不得重叠。
    const CPU_MAP: &'static [CpuMapEntry];

    /// 内核之间共享的物理 RAM。
    const SHARED_RAM: &'static [SharedRam];

    /// 加载器按 Normal 内存属性恒等映射的 RAM 物理区间。
    const LOADER_RAM: &'static [PhysRange];

    /// 加载器按 Device 内存属性映射的 MMIO 物理区间。
    /// 其 1 GiB 块地址包络映射到 RAM 恒等映射之后，涵盖包络内的空洞。
    /// Device 与 [`Self::LOADER_RAM`] 的 1 GiB 块地址包络须互不重叠。
    /// 使用 [`crate::phys_to_device_virt`] 获取映射后的虚拟地址。
    const LOADER_MMIO: &'static [PhysRange];

    /// 启动时配置的 SPI 路由，每个 `INTID` 最多出现一次。
    /// 每条需要投递到内核的 SPI 在此指定目标核和触发方式。
    const SPI_ROUTES: &'static [SpiRoute];

    /// 早期串口的具体驱动类型。
    type Serial: EarlySerial + 'static;

    /// 板级代码构造的早期串口实例，其寄存器须在 [`Self::LOADER_MMIO`] 内。
    /// 主核进入 Rust 时初始化该实例，届时串口的电源、时钟和引脚须已就绪。
    const SERIAL: &'static Self::Serial;

    /// 中断控制器的初始化实现。
    type Irqchip: EarlyIrqchip + 'static;

    /// 板级代码构造的中断控制器实例，其 MMIO 寄存器须在 [`Self::LOADER_MMIO`] 内。
    const IRQCHIP: &'static Self::Irqchip;

    /// 启动核在建立常规 MMIO 映射和初始化设备前执行一次。
    /// 调用时本地 IRQ 已屏蔽，钩子执行期间须保持屏蔽。
    fn early_init() {}

    /// 启动核在所有从核钩子完成后执行一次，完成交接前的板级收尾。
    /// 调用时本地 IRQ 已屏蔽，钩子执行期间须保持屏蔽。
    fn late_init() {}

    /// SPI 路由就绪后，各从核在本核执行一次，多个从核可以并发执行。
    /// 调用时本地 IRQ 已屏蔽，钩子执行期间须保持屏蔽。
    fn secondary_init() {}
}
