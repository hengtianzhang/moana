// SPDX-License-Identifier: Apache-2.0
//! 加载器传给内核的启动信息。

use core::fmt;
use core::sync::atomic::{AtomicU32, Ordering};

use moa_elf::SegmentFlags;
use moa_types::newtype;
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
/// 表的起点须按元素类型对齐，整张表须位于固定头部末尾与本核 `TTBR0` 根表之间。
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

/// 首个用户任务的初始栈，由内核分配并映射物理页。
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct RootTaskStack {
    /// 用户栈最低虚拟地址，包含。
    pub base: u64,
    /// 用户栈虚拟地址上界，也是初始 `SP_EL0`。
    pub top: u64,
    /// ELF 的 `PT_GNU_STACK.p_flags`。
    pub flags: SegmentFlags,
}

/// 首个用户任务的装载段和初始栈布局。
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
    /// ELF 声明的用户栈虚拟范围与权限。
    pub stack: RootTaskStack,
}

newtype! {
    /// 内核启动状态字。零表示确认，`u32::MAX` 表示等待回复，其余值为内核报告的错误码。
    pub struct KernelBootStatus(u32);
}

impl KernelBootStatus {
    /// 内核已确认交接。
    pub const ACK: Self = Self::from(0);
    /// 启动信息的标识与 [`BootInfo::MAGIC`] 不符。
    pub const INVALID_BOOTINFO_MAGIC: Self = Self::from(1);
    /// 启动信息的虚拟地址或长度与内核入口映射不符。
    pub const INVALID_BOOTINFO_LAYOUT: Self = Self::from(2);
    /// 本核系统计数器频率与内核配置不符。
    pub const COUNTER_FREQUENCY_MISMATCH: Self = Self::from(3);
    /// 固件版本查询失败，或 PSCI 版本不高于 0.2。
    pub const UNSUPPORTED_PSCI_VERSION: Self = Self::from(4);
    /// 本核的硬件能力不满足内核镜像的要求。
    pub const CPU_CAP_MISMATCH: Self = Self::from(5);
    /// 内核无法登记启动内存区间或保留已占用的物理内存。
    pub const MEMBLOCK_FAILED: Self = Self::from(6);
    /// 等待内核回复。
    pub const PENDING: Self = Self::from(u32::MAX);
}

impl fmt::Display for KernelBootStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::ACK => f.write_str("ACK"),
            Self::INVALID_BOOTINFO_MAGIC => f.write_str("invalid BootInfo magic"),
            Self::INVALID_BOOTINFO_LAYOUT => f.write_str("invalid BootInfo layout"),
            Self::COUNTER_FREQUENCY_MISMATCH => f.write_str("counter frequency mismatch"),
            Self::UNSUPPORTED_PSCI_VERSION => f.write_str("unsupported PSCI version"),
            Self::CPU_CAP_MISMATCH => f.write_str("CPU capability mismatch"),
            Self::MEMBLOCK_FAILED => f.write_str("memblock initialization failed"),
            Self::PENDING => f.write_str("Pending"),
            code => write!(f, "error {}", code.value()),
        }
    }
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

    /// 本核私有 RAM 恒等映射的 PGD 物理地址，其后紧接 PUD 页。
    /// 内核接管高地址栈和异常向量后，将此地址写入 `TTBR0_EL1`。
    pub idmap_pgd: PhysAddr,
    /// 对应内核链接基址 `__kernel_start` 的实际物理地址。
    /// 内核各 `PT_LOAD` 段使用相同的虚实地址偏移。
    pub kernel_phys_base: PhysAddr,
    /// 加载器初始化为 [`KernelBootStatus::PENDING`]，随后以 `Acquire` 读取内核回复。
    /// 固定头部和本字段的可写映射须独立于 `magic` 的值保持有效。
    pub kernel_status: AtomicU32,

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
    /// 启动信息的固定标识，按小端表示为 `MOABOOT\0`。
    pub const MAGIC: u64 = u64::from_le_bytes(*b"MOABOOT\0");

    /// 从核在交接完成或启动失败时调用一次，以 `Release` 发布最终状态。
    pub fn report_kernel_status(&self, status: KernelBootStatus) {
        self.kernel_status.store(status.value(), Ordering::Release);
    }
}
