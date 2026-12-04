// SPDX-License-Identifier: Apache-2.0
//! 初始根任务的能力和启动信息。
//!
//! 根任务在 EL0 入口收到的 `x0` 和初始 `SP` 均指向 [`RootBootInfo`]。
//! 启动信息和尾表紧贴栈区上界。IPC buffer 位于单独映射的可读写页，
//! 用户地址由 [`RootBootInfo::ipc_buffer`] 给出，对应的能力为 [`InitialCap::IpcBufferFrame`]。
//! 镜像、栈和下级页表的能力直接安装在根 CNode，槽位范围由启动信息给出。
//!
//! ## `AArch64` 启动栈布局
//!
//! 下图的固定地址取自默认用户链接布局。带 `+` 的偏移相对于入口 `x0`。
//! `N` 是 [`RootBootInfo::memory`] 的表项数，`M` 是 [`RootBootInfo::spi_intids`] 的表项数。
//!
//! ```text
//! Low addresses
//! 0x0000_ffff_ffff_c000  +--------------------------------------+  stack_base
//!                        | Stack grows toward lower addresses   |
//!                        +--------------------------------------+  +0x00 (x0 = initial SP)
//!                        | RootBootInfo header (160 B)          |
//!                        |   +0x00 cpuid, +0x04 cnode_radix     |
//!                        |   +0x08 first_free_slot              |
//!                        |   +0x10 ipc_buffer                   |
//!                        |   +0x18 stack_base                   |
//!                        |   +0x20 memory (offset, count)       |
//!                        |   +0x28 spi_intids (offset, count)   |
//!                        |   +0x30 cpu_count                    |
//!                        |   +0x38 app_package (start, end)     |
//!                        |   +0x48 dma_cache_alignment          |
//!                        |   +0x50 hwcap (3 x u64)              |
//!                        |   +0x68 image_frames (start, end)    |
//!                        |   +0x78 stack_frames (start, end)    |
//!                        |   +0x88 page_tables (start, end)     |
//!                        |   +0x98 domain_count                 |
//!                        |   +0x9c debug_slots (2 B)            |
//!                        |   +0x9e padding (2 B)                |
//!                        +--------------------------------------+  +160 (memory.offset)
//!                        | BootMemory[N] (32 B per entry)       |
//!                        +--------------------------------------+  +160 + 32*N (spi_intids.offset)
//!                        | SPI INTID[M] (u16, 2 B per entry)    |
//!                        +--------------------------------------+  +160 + 32*N + 2*M
//!                        | Stack-end padding (0-14 B)           |
//! 0x0001_0000_0000_0000  +--------------------------------------+  exclusive stack end
//! High addresses
//! ```
//!
//! 内核从栈区上界减去头部和两张表的总长度，再向下对齐到 16 字节，得到初始 SP。
//! 对齐产生的填充在 SPI 表之后。头部、两张表和填充均位于栈区最高的 4 KiB 页内，
//! 默认布局下该页起点为 `0x0000_ffff_ffff_f000`。
//! 默认栈区总长 16 KiB，初始 SP 到栈区下界的距离是根任务实际可用的栈空间。

use moa_types::repr_enum;

use crate::{HwCap, IpcBuffer, PhysAddr};

repr_enum! {
    /// 根任务初始 CSpace 中的固定能力槽。
    ///
    /// 槽零保留为空，能力地址按启动信息中的完整根深度解析。
    pub enum InitialCap: u64, start = 1, step = 1 {
        /// 根 CNode。
        RootCNode,
        /// 根任务线程。
        RootTcb,
        /// 根任务地址空间。
        RootVSpace,
        /// 根任务调度上下文。
        RootSchedContext,
        /// 本核调度控制。
        SchedControl,
        /// 中断控制。
        IrqControl,
        /// ASID 控制。
        AsidControl,
        /// 初始 ASID 池。
        AsidPool,
        /// 调度域控制。
        DomainControl,
        /// 每个根任务持有四组权限齐全的电源管理能力。
        PowerControl,
        /// 根任务 IPC buffer 所在的 4 KiB Frame，已映射到根地址空间。
        /// 缓冲区占用页首 1 KiB，其余 3 KiB 由根任务支配。
        IpcBufferFrame,
        /// 根任务初始绑定的 FP/SIMD 上下文。
        RootFpContext,
    }
}

/// 启动信息块内连续存放的表，起点须按表项类型对齐。
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct BootTable {
    /// 相对于启动信息块起点的字节偏移。
    pub offset: u32,
    /// 表项数。
    pub count: u32,
}

/// 根 `CNode` 中连续的一段启动能力槽。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct BootSlots {
    /// 首个能力地址。
    pub start: u64,
    /// 排他终点。
    pub end: u64,
}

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

/// 根任务可重类型化的物理内存。共享 RAM 和设备只能产生 Frame 或子 Untyped。
#[repr(u64)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootMemoryKind {
    /// 本核独占的普通物理内存。
    Private,
    /// 内核间共享的普通内存，保留原有内容。
    Shared,
    /// 设备寄存器。
    Device,
}

/// 一个连续物理区间及覆盖整个区间的初始 Untyped 能力。
#[derive(Debug, Clone, Copy)]
#[repr(C)]
pub struct BootMemory {
    /// 两端均按页对齐的物理区间。
    pub range: PhysRange,
    /// 覆盖本区间的 Untyped 能力地址。
    pub slot: u64,
    /// 可创建的对象类型及物理内存属性。
    pub kind: BootMemoryKind,
}

/// 本核用户态可用的硬件调试槽数。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct DebugSlots {
    /// 指令断点槽数。指令槽从编号零开始。
    pub breakpoint_count: u8,
    /// 数据观察点槽数。数据槽从 `breakpoint_count` 开始编号。
    pub watchpoint_count: u8,
}

impl DebugSlots {
    /// 本核没有可用的硬件调试槽。
    pub const NONE: Self = Self { breakpoint_count: 0, watchpoint_count: 0 };

    /// 返回两类调试槽的总数。
    #[inline]
    pub const fn slot_count(self) -> usize {
        self.breakpoint_count as usize + self.watchpoint_count as usize
    }
}

/// 每核首个用户任务通过 x0 收到的启动信息。尾随表偏移均相对于本头部起点。
#[repr(C)]
#[derive(Debug)]
pub struct RootBootInfo {
    /// 根任务所在 CPU 的逻辑核号。
    pub cpuid: u32,
    /// 根 `CNode` 的槽索引位宽。使用完整的 64 位能力地址。
    pub cnode_radix: u32,
    /// 根任务启动时可分配的槽位范围为 `first_free_slot..(1 << cnode_radix)`。
    pub first_free_slot: u64,
    /// 已绑定的 IPC buffer 用户地址。
    pub ipc_buffer: *mut IpcBuffer,
    /// 根任务初始栈映射的最低用户虚拟地址，栈向低地址增长。
    pub stack_base: u64,
    /// 根任务的内存区间表，表项为 [`BootMemory`]。
    pub memory: BootTable,
    /// 本核可领取的 SPI INTID 表，表项为 `u16`。
    pub spi_intids: BootTable,
    /// 已启动的内核实例数量，供构造 IPI 目标掩码使用。
    pub cpu_count: u64,
    /// 共享应用包的物理区间。
    pub app_package: PhysRange,
    /// DMA 缓冲区起点和预留长度的缓存隔离对齐，单位为字节。零表示无需额外对齐。
    pub dma_cache_alignment: usize,
    /// 本核向 EL0 通告的硬件能力，依次为 `HWCAP`、`HWCAP2` 和 `HWCAP3`。
    /// 线程使用 FP 或 ASIMD 须绑定浮点上下文，根线程在启动时已绑定。
    pub hwcap: [u64; HwCap::WORDS],
    /// 根任务镜像的已映射 Frame 能力，按虚拟地址排列。
    pub image_frames: BootSlots,
    /// 已映射的栈页 Frame 能力，从 `stack_base` 起按虚拟地址排列。
    /// 最后一槽对应包含此启动信息的栈顶页。
    pub stack_frames: BootSlots,
    /// 用户地址空间的下级 `PageTable` 能力。
    /// 按所覆盖的起始虚拟地址排列，同地址的父表在子表之前。
    pub page_tables: BootSlots,
    /// 本核开放的调度域数量，域编号从零开始。根线程初始位于域 0。
    pub domain_count: u32,
    /// 本核的指令断点和数据观察点槽数。
    pub debug_slots: DebugSlots,
}

impl RootBootInfo {
    /// 本核是否向用户程序提供指定的硬件能力。
    #[inline]
    pub const fn has_hwcap(&self, cap: HwCap) -> bool {
        self.hwcap[cap.word_index()] & cap.word_mask() != 0
    }
}
