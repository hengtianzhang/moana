// SPDX-License-Identifier: Apache-2.0
//! 加载器传给内核的启动信息。

use core::sync::atomic::AtomicU32;

use moa_uapi::PhysAddr;

/// 左闭右开的物理地址区间。
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct PhysRange {
    /// 起始物理地址，包含。
    pub start: PhysAddr,
    /// 结束物理地址，不包含。
    pub end: PhysAddr,
}

impl PhysRange {
    /// 从起止物理地址构造左闭右开区间。
    pub const fn new(start: u64, end: u64) -> Self {
        Self { start: PhysAddr::from(start), end: PhysAddr::from(end) }
    }

    /// 从起始物理地址和字节数构造左闭右开区间。
    ///
    /// # Panics
    /// 排他终点超出 `u64` 时触发。
    pub const fn from(start: PhysAddr, size: u64) -> Self {
        Self::new(start.value(), start.value().strict_add(size))
    }

    /// 终点小于或等于起点时，区间为空。
    pub const fn is_empty(&self) -> bool {
        self.end.value() <= self.start.value()
    }
}

/// [`BootInfo`] 块内连续存放的表。
///
/// 表的起点须按元素类型对齐，整张表须位于固定头部末尾与 PGD 起点之间。
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct BootTable {
    /// 相对于启动信息块起点的字节偏移。
    pub offset: u32,
    /// 表项数。
    pub count: u32,
}

/// 已装载映像的物理位置、目标虚拟地址和大小。
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct ImageRegion {
    /// 装载后的物理起始地址。
    pub paddr: PhysAddr,
    /// 用户地址空间中的虚拟起始地址。
    pub vaddr: u64,
    /// 区域的字节数。
    pub len: u64,
}

/// 加载器已经装载好的首个用户任务。
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct RootTaskImage {
    /// 用户态虚拟入口地址。
    pub entry: u64,
    /// 按可读、可执行权限映射的区域。
    pub text: ImageRegion,
    /// 按只读权限映射的区域，包含用户运行库所需的只读数据。
    pub rodata: ImageRegion,
    /// 可读写段中由 ELF 文件初始化的区域。
    pub data: ImageRegion,
    /// 可读写段中由加载器清零的尾部，与 `data` 一起映射。
    pub bss: ImageRegion,
}

/// 加载器通过 `x0` 传给内核的本核启动信息。
///
/// `x0` 携带结构体在内核 `TTBR1` 入口映射中的虚拟地址。
/// 固定头部和尾随表存放在同一连续区间内。
/// 内核先校验 [`Self::magic`] 和 [`Self::byte_len`]，再读取各表。
#[derive(Debug)]
#[repr(C)]
pub struct BootInfo {
    /// 固定值 [`Self::MAGIC`]。
    pub magic: u64,
    /// 从 `BootInfo` 起点到内核物理装载基址的字节数。
    /// 涵盖头部、尾随表、临时页表和这些区域之间的对齐填充。
    pub byte_len: u32,
    /// 在板型 CPU 映射表中的逻辑编号。
    pub cpuid: u32,

    /// 对应内核链接基址 `__kernel_start` 的实际物理地址。
    /// 内核各 `PT_LOAD` 段使用相同的虚实地址偏移。
    pub kernel_phys_base: PhysAddr,
    /// 由加载器初始化为零的交接标记。
    /// 从核脱离加载器后以 `Release` 写入 [`Self::LOADER_ACK_MAGIC`]。
    pub loader_ack: AtomicU32,

    /// 已经装载到本核私有 RAM 的首个用户任务。
    pub root_task: RootTaskImage,
    /// 所有内核共用的应用包，区间须完全位于 `shared_ram` 中。
    pub app_package: PhysRange,

    /// 所有启动核的 `MPIDR_EL1` affinity 表，元素为 `u64`，保留原寄存器位位置。
    /// 表的下标就是逻辑 CPU 编号。
    pub cpu_affinities: BootTable,
    /// 板型分配给本核的完整私有 RAM 区间表，元素为 [`PhysRange`]。
    pub private_ram: BootTable,
    /// 所有内核共用的完整共享 RAM 区间表，元素为 [`PhysRange`]。
    pub shared_ram: BootTable,
    /// 板型分配给本核的设备 MMIO 区间表，元素为 [`PhysRange`]。
    pub devices: BootTable,
    /// 板型分配给本核的 SPI 硬件 INTID 表，元素为 `u16`。
    /// 每 8 字节存放四个 INTID，末组未使用的槽填零。
    /// 表项数记录实际分配的 INTID 数量。
    pub spi_intids: BootTable,
}

impl BootInfo {
    /// 从核脱离加载器后写入的交接确认值。
    pub const LOADER_ACK_MAGIC: u32 = u32::from_le_bytes(*b"LEFT");
    /// 启动信息的固定标识，按小端表示为 `MOABOOT\0`。
    pub const MAGIC: u64 = u64::from_le_bytes(*b"MOABOOT\0");
}
