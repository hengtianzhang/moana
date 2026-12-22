// SPDX-License-Identifier: Apache-2.0
//! 加载器传给内核的启动信息。

use core::sync::atomic::{AtomicU32, Ordering};
use core::{fmt, result};

use moa_elf::SegmentFlags;
use moa_types::newtype;
use moa_uapi::{BootTable, PhysAddr, PhysRange};

use crate::{BootIts, BootLpis};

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
    /// 用户栈区的排他上界，内核在此地址下方放置根任务启动信息。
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
    /// 加载器与内核共用的交接状态字。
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
    /// 固件版本查询失败，或 PSCI 版本低于 0.2。
    pub const UNSUPPORTED_PSCI_VERSION: Self = Self::from(4);
    /// 板型的挂起状态编码与固件支持的格式不符。
    pub const INVALID_SUSPEND_STATE: Self = Self::from(5);
    /// 本核的硬件能力不满足内核镜像的要求。
    pub const CPU_CAP_MISMATCH: Self = Self::from(6);
    /// 本核的调度域数量超出支持范围。
    pub const INVALID_DOMAIN_COUNT: Self = Self::from(7);
    /// 中断号范围、SPI 归属或 GIC 启动数据不符合交接协议。
    pub const INVALID_IRQ_CONFIG: Self = Self::from(8);
    /// 内核无法登记启动内存、保留在用区间或建立内核及恢复页表。
    pub const MEMBLOCK_FAILED: Self = Self::from(9);
    /// 加载器已读到 ACK 并结束对本核启动信息的访问。
    pub const RELEASED: Self = Self::from(u32::MAX - 1);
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
            Self::INVALID_SUSPEND_STATE => f.write_str("invalid suspend state"),
            Self::CPU_CAP_MISMATCH => f.write_str("CPU capability mismatch"),
            Self::INVALID_DOMAIN_COUNT => f.write_str("invalid scheduling domain count"),
            Self::INVALID_IRQ_CONFIG => f.write_str("invalid interrupt configuration"),
            Self::MEMBLOCK_FAILED => f.write_str("boot memory setup failed"),
            Self::RELEASED => f.write_str("Released"),
            Self::PENDING => f.write_str("Pending"),
            code => write!(f, "error {}", code.value()),
        }
    }
}

/// 以内核启动状态表示错误的结果。
pub type Result<T> = result::Result<T, KernelBootStatus>;

/// 加载器按逻辑核号写入各份启动信息的 CPU 拓扑。
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct BootCpu {
    /// 目标核的 MPIDR affinity，保留寄存器中的位位置。
    pub affinity: u64,
    /// 目标内核常驻 PSCI 恢复入口的物理地址。
    pub resume: PhysAddr,
}

/// 加载器通过 `x0` 传给内核的本核启动信息。
///
/// `x0` 携带结构体在内核 `TTBR1` 入口映射中的虚拟地址。
/// 固定头部和尾随表存放在同一连续区间内。
/// 各表须完整位于固定头部末尾与本核 `TTBR0` 根表之间。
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
    /// 加载器将从核状态初始化为 [`KernelBootStatus::PENDING`]，
    /// 收到 ACK 后写入 [`KernelBootStatus::RELEASED`]。主核交接时直接设为 `RELEASED`。
    /// 固定头部和本字段的可写映射须独立于 `magic` 的值保持有效。
    pub kernel_status: AtomicU32,
    /// 本核开放的调度域数量，至少为一且不超过 [`Self::MAX_DOMAINS`]。
    pub domain_count: u32,
    /// 加载器从分发器读取的常规 INTID 数量。
    pub irq_count: u32,

    /// 已经装载到本核私有 RAM 的首个用户任务。
    pub root_task: RootTaskImage,
    /// 应用包的字节区间，无包时为空。
    pub app_package: PhysRange,

    /// 按逻辑核号索引的 [`BootCpu`] 表，本核持有独立副本。
    pub cpus: BootTable,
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
    /// 中断控制器的启动数据，`count` 为字节数，格式由板型的中断控制器决定。
    /// 交接格式见 [`IrqchipConfig`](crate::IrqchipConfig)。
    pub irqchip_data: BootTable,
    /// 分配给本核的连续 LPI INTID 范围。
    pub lpi_intids: BootLpis,
}

impl BootInfo {
    /// 启动信息的固定标识，按小端表示为 `MOABOOT\0`。
    pub const MAGIC: u64 = u64::from_le_bytes(*b"MOABOOT\0");

    /// 每个内核实例支持的最大调度域数量。
    pub const MAX_DOMAINS: u32 = 16;

    /// 校验本核开放的调度域数量。
    ///
    /// # Errors
    /// 数量为零或超过 [`Self::MAX_DOMAINS`] 时返回无效域数量错误。
    #[inline]
    pub const fn validate_domain_count(count: u32) -> Result<()> {
        if count > 0 && count <= Self::MAX_DOMAINS {
            Ok(())
        } else {
            Err(KernelBootStatus::INVALID_DOMAIN_COUNT)
        }
    }

    /// 内核在交接完成或启动失败时，以 `Release` 发布状态。
    pub fn report_kernel_status(&self, status: KernelBootStatus) {
        self.kernel_status.store(status.value(), Ordering::Release);
    }

    /// 按逻辑核号排列的 CPU 拓扑。
    ///
    /// # Safety
    /// 启动块须符合交接协议，尾表在借用期间须有效且只读。
    #[inline(always)]
    pub unsafe fn cpus(&self) -> &[BootCpu] {
        // SAFETY: 交接协议规定此表的元素为 BootCpu。
        unsafe { self.cpus.as_slice(self) }
    }

    /// 本核私有 RAM 区间。
    ///
    /// # Safety
    /// 启动块须符合交接协议，尾表在借用期间须有效且只读。
    #[inline(always)]
    pub unsafe fn private_ram(&self) -> &[PhysRange] {
        // SAFETY: 交接协议规定此表的元素为 PhysRange。
        unsafe { self.private_ram.as_slice(self) }
    }

    /// 所有内核共用的共享 RAM 区间。
    ///
    /// # Safety
    /// 启动块须符合交接协议，尾表在借用期间须有效且只读。
    #[inline(always)]
    pub unsafe fn shared_ram(&self) -> &[PhysRange] {
        // SAFETY: 交接协议规定此表的元素为 PhysRange。
        unsafe { self.shared_ram.as_slice(self) }
    }

    /// 本核可使用的设备 MMIO 区间。
    ///
    /// # Safety
    /// 启动块须符合交接协议，尾表在借用期间须有效且只读。
    #[inline(always)]
    pub unsafe fn devices(&self) -> &[PhysRange] {
        // SAFETY: 交接协议规定此表的元素为 PhysRange。
        unsafe { self.devices.as_slice(self) }
    }

    /// 本核可领取的 SPI INTID。
    ///
    /// # Safety
    /// 启动块须符合交接协议，尾表在借用期间须有效且只读。
    #[inline(always)]
    pub unsafe fn spi_intids(&self) -> &[u16] {
        // SAFETY: 交接协议规定此表的元素为 u16。
        unsafe { self.spi_intids.as_slice(self) }
    }

    /// 加载器交接的中断控制器私有数据。
    ///
    /// # Safety
    /// 启动块须符合交接协议，尾表在借用期间须有效且只读。
    #[inline(always)]
    pub unsafe fn irqchip_data(&self) -> &[u8] {
        // SAFETY: 交接协议规定此表按字节读取。
        unsafe { self.irqchip_data.as_slice(self) }
    }

    /// 借用 ITS 恢复表。
    ///
    /// # Safety
    /// `irqchip_data` 须符合 `GICv3` 尾表布局，借用期间有效且只读。
    #[inline(always)]
    pub unsafe fn its(&self) -> &[BootIts] {
        if self.irqchip_data.count == 0 {
            return &[];
        }
        let table = BootTable {
            offset: self.irqchip_data.offset,
            count: self.irqchip_data.count / BootIts::BYTES,
        };
        // SAFETY: 调用方保证 ITS 尾表的布局和生命周期。
        unsafe { table.as_slice(self) }
    }
}
