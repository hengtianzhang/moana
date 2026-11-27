// SPDX-License-Identifier: Apache-2.0
//! 加载器的编译期配置。

use moa_boot::{PhysRange, PsciConduit};
use moa_uapi::IrqTrigger;

/// 一个启动核心及其资源配置。
#[derive(Clone, Copy, Debug)]
pub struct CpuMapEntry {
    /// `MPIDR_EL1` 中 `Aff3` 至 `Aff0` 的位，保留其寄存器位置。
    pub mpidr_affinity: u64,
    /// 对应的内核配置组。
    pub core_group: usize,
    /// 分配给本核的私有 RAM，可包含多个不连续区间。
    /// 每个区间须由 [`LdrConfig::LOADER_RAM`] 完整覆盖。
    pub ram: &'static [PhysRange],
    /// 提供给本核内核的设备 MMIO 物理区间，可包含多个不连续区间。
    /// 设备是否共享以及如何协调访问，由用户定义和管理。
    /// 设备区间须与 [`LdrConfig::LOADER_RAM`] 互不重叠。
    /// 加载器访问的设备由 [`LdrConfig::LOADER_MMIO`] 描述。
    pub devices: &'static [PhysRange],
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

    /// 系统计数器的频率，单位为 `Hz`，须与 `CNTFRQ_EL0` 一致。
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
    const SPI_ROUTES: &'static [SpiRoute];

    /// 板型提供的全部物理 RAM，可包含多个不连续区间。
    /// 须完整覆盖各核的私有 RAM 和 [`Self::SHARED_RAM`]。
    /// 加载器按 Normal 内存属性建立恒等映射。
    const LOADER_RAM: &'static [PhysRange];

    /// 加载器分配页表的物理 RAM，宜选在启动主核私有 RAM 的低地址处。
    /// 区间须位于启动主核的私有 RAM 内，按页对齐，并与加载器映像分开。
    const LOADER_ALLOC_RAM: PhysRange;

    /// 加载器访问的设备寄存器物理区间，可包含多个不连续区间。
    /// 包括早期串口和中断控制器，按 Device 内存属性映射。
    /// 各段使用相同的虚实地址差，映射到 RAM 恒等映射之后。
    /// MMIO 与 [`Self::LOADER_RAM`] 的实际物理区间须互不重叠。
    /// 1 GiB 块可能覆盖区间边缘的空洞，设备须经 Device 虚拟地址访问。
    const LOADER_MMIO: &'static [PhysRange];

    /// 早期串口的具体驱动类型。
    type Serial: EarlySerial + 'static;

    /// 板级代码构造的早期串口实例，其寄存器须在 [`Self::LOADER_MMIO`] 内。
    /// 主核在 [`Self::early_init`] 返回后初始化串口，届时电源、时钟和引脚须已就绪。
    const SERIAL: &'static Self::Serial;

    /// 中断控制器的初始化实现。
    type Irqchip: EarlyIrqchip + 'static;

    /// 板级代码构造的中断控制器实例，其 MMIO 寄存器须在 [`Self::LOADER_MMIO`] 内。
    const IRQCHIP: &'static Self::Irqchip;

    /// 主核在常规 MMIO 映射建立后、串口和中断控制器初始化前执行一次。
    /// 调用时本地 IRQ 已屏蔽，钩子执行期间须保持屏蔽。
    fn early_init() {}

    /// 主核在所有从核上线、配置 SPI 路由并解除本核异常屏蔽后执行一次。
    /// 此钩子可与从核的 [`Self::secondary_init`] 并行执行。
    fn late_init() {}

    /// 各从核在本地中断接口初始化、解除异常屏蔽并发布上线状态后执行一次。
    /// 多个从核可并发执行此钩子，主核可以同时配置 SPI 路由。
    fn secondary_init() {}
}
