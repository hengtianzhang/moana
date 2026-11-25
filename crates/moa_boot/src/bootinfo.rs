// SPDX-License-Identifier: Apache-2.0
//! 加载器传给内核的启动信息。

use core::sync::atomic::AtomicU32;

use moa_uapi::PhysAddr;

/// [`BootInfo`] 的固定标识，按小端表示为 `MOABOOT\0`。
pub const BOOT_INFO_MAGIC: u64 = u64::from_le_bytes(*b"MOABOOT\0");

/// 从核脱离加载器后写入的交接确认值。
pub const LOADER_ACK_MAGIC: u32 = u32::from_le_bytes(*b"LEFT");

/// 左闭右开的物理地址区间。
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct PhysRange {
    /// 起始物理地址，包含。
    pub start: PhysAddr,
    /// 结束物理地址，不包含。
    pub end: PhysAddr,
}

/// [`BootInfo`] 块内连续存放的一组 [`PhysRange`]。
///
/// 表的起点须按 [`PhysRange`] 对齐，整张表须落在 [`BootInfo::byte_len`] 所限定的范围内。
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct RangeTable {
    /// 相对于启动信息块起点的字节偏移。
    pub offset: u32,
    /// 区间元素数。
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
/// `x0` 携带结构体的物理地址，内核入口可通过加载器的 RAM 恒等映射访问启动信息块。
/// 启动信息块也由本核的 `TTBR1` 入口映射覆盖。
/// 固定头部和尾随区间表存放在同一连续区间内。
/// 内核先校验 [`Self::magic`] 和 [`Self::byte_len`]，再读取区间表。
#[derive(Debug)]
#[repr(C)]
pub struct BootInfo {
    /// 固定值 [`BOOT_INFO_MAGIC`]。
    pub magic: u64,
    /// 整个启动信息块的字节数，包含头部、尾随区间表及其对齐填充。
    pub byte_len: u32,
    /// 在板型 CPU 映射表中的逻辑编号。
    pub cpuid: u32,
    /// `MPIDR_EL1` 的 affinity 位，保留原寄存器位置。
    pub mpidr_affinity: u64,

    /// 对应内核链接基址 `__kernel_start` 的实际物理地址。
    /// 内核各 `PT_LOAD` 段使用相同的虚实地址偏移。
    pub kernel_phys_base: PhysAddr,
    /// 本核临时 `TTBR1` 页表的物理区间，连续三页，每页 4 KiB。
    /// 从按 4 KiB 对齐的 `start` 起依次存放 `PGD`、`PUD` 和 `PMD`。
    /// `start` 是 `TTBR1_EL1` 的根页表物理基址。
    pub boot_page_tables: PhysRange,
    /// 由加载器初始化为零的交接标记。
    /// 从核脱离加载器后以 `Release` 写入 [`LOADER_ACK_MAGIC`]。
    pub loader_ack: AtomicU32,

    /// 已经装载到本核私有 RAM 的首个用户任务。
    pub root_task: RootTaskImage,
    /// 所有内核共用的应用包，区间须完全位于 `shared_ram` 中。
    pub app_package: PhysRange,

    /// 本核完成入口交接后可分配的私有 RAM 区间表。
    pub usable_ram: RangeTable,
    /// 所有内核共用的共享 RAM 区间表。
    pub shared_ram: RangeTable,
    /// 分配给本核的设备 MMIO 区间表。
    pub devices: RangeTable,
}
