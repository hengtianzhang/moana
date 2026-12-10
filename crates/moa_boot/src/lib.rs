// SPDX-License-Identifier: Apache-2.0
//! 板型工具、加载器和内核共用的启动类型与交接协议。
//!
//! # 加载器与内核的交接契约
//!
//! ## 内存归属
//!
//! 加载器映像 `[_head, _end)` 须位于实际启动主核的私有 RAM 中。
//! 该区间包括加载器代码、数据、嵌入包、启动栈、PGD 和 BSS。
//! 加载器为自身页表分配的物理页也须位于启动主核的私有 RAM 中。
//! 内核映像、首个用户任务、`BootInfo` 和交接后仍需访问的数据，
//! 均须与加载器映像及其分配的页表页分开。
//! 共享 RAM 由所有启动核的内核共用，与各核私有 RAM 分开。
//! 加载器原样传递板型配置中的本核私有 RAM、共享 RAM 和本核设备 MMIO 区间。
//! 各核的 [`BootInfo::cpus`] 尾表各自保存在私有 RAM 中，按逻辑核号索引。
//!
//! ## SPI 分配
//!
//! 加载器配置 SPI 的路由和触发方式，交接时各条 SPI 保持禁用。
//! [`BootInfo::irq_count`] 记录硬件实现的常规 INTID 数量，
//! [`BootInfo::spi_intids`] 记录分配给本核的 SPI 硬件 INTID。
//! 内核须以该表限制 `IrqControl` 的 SPI 领取范围。
//! 首个用户任务通过内核提供的启动信息获知本核分配到的 SPI INTID。
//! [`BootInfo::irqchip_data`] 保存加载器交接的中断控制器私有数据。
//! `GICv3` 的重分发器区间由加载器和内核共用的 [`GicV3Config`] 给出。
//!
//! ## 私有 RAM 布局
//!
//! 在内核映像前的 32 MiB 前缀高端，依次放置 `BootInfo` 和临时页表。
//! `BootInfo` 按类型对齐，头部和尾随表位于同一连续区间。
//! 尾随表之后依次是本核的 `TTBR0` 和 `TTBR1` 启动页表，末端紧接内核装载基址。
//! 内核的 `.init.*` 段放在内核映像起点，常驻段随后放置。
//! 首个用户任务紧贴本核私有 RAM 的高地址端，末端向下对齐到 4 KiB。
//! 从首个用户任务起点减去按页对齐的内核映像大小，再向下对齐到 2 MiB，
//! 得到内核装载基址。内核映像末尾到首个用户任务起点的间隔小于 2 MiB。
//! 其中可分配的完整物理页最多占 2 MiB 减 4 KiB。
//! [`BootInfo::byte_len`] 从 `BootInfo` 起点计到图中 Padding 2 的末尾，
//! 即内核物理装载基址。
//!
//! 下图以连续的私有 RAM 为例，左侧为物理地址，右侧为临时 `TTBR1` 虚拟地址。
//!
//! ```text
//! Low addresses
//! 4 GiB - 30 MiB  0x0_fe20_0000  +--------------------------------+  0xffff_0000_0000_0000
//!                                | Lower end of 32 MiB prefix     |
//!                                +--------------------------------+
//!                                | BootInfo header                |
//!                                +--------------------------------+
//!                                | Padding 0 (0 bytes)            |
//!                                +--------------------------------+
//!                                | Trailing tables                |
//!                                +--------------------------------+
//!                                | Padding 1 (0 bytes)            |
//!                                +--------------------------------+
//!                                | TTBR0 PGD                      |
//!                                | TTBR0 PUD x N                  |
//!                                +--------------------------------+
//!                                | TTBR1 PGD                      |
//!                                | TTBR1 PUD x P                  |
//!                                | TTBR1 PMD x M                  |
//!                                +--------------------------------+
//!                                | Padding 2 (0 bytes)            |
//! 4 GiB + 2 MiB   0x1_0020_0000  +--------------------------------+  0xffff_0000_0200_0000
//!                                | Kernel .init.*                 |
//!                                | Kernel resident segments       |
//!                                +--------------------------------+
//!                                | Padding 3 (< 2 MiB)            |
//!                                +--------------------------------+
//!                                | root task                      |
//!                                +--------------------------------+
//!                                | Padding 4 (< 4 KiB)            |
//! Top of this CPU's private RAM  +--------------------------------+
//! High addresses
//! ```
//!
//! `BootInfo` 头部大小已满足尾随表的对齐要求，
//! 因此对齐填充 0 为零。
//! SPI 表与中断控制器启动数据依次存放，各自的末尾填充到 8 字节对齐。
//! `BootInfo` 从 `TTBR0` 根表起点向低地址倒排，头部和各表的总长度满足类型对齐，
//! 因此对齐填充 1 为零。
//! 临时页表从 2 MiB 对齐的内核起点向低地址倒排，对齐填充 2 因此为零。
//!
//! ## 内核入口映射
//!
//! 各核的 `TTBR1` 入口映射均从 [`KERNEL_WINDOW_BASE`] 开始，
//! 对应各自私有 RAM 内按 2 MiB 对齐的物理映射起点。
//! 窗口内的虚拟地址和物理地址相对于各自映射起点的偏移相同。
//! 所有内核的链接虚拟基址固定为 [`KERNEL_LINK_BASE`]，
//! 物理装载基址为本核的物理映射起点加 [`KERNEL_OFFSET`]。
//! 入口寄存器 `x0` 携带 `BootInfo` 的内核虚拟地址，
//! 等于 [`KERNEL_LINK_BASE`] 减去 [`BootInfo::byte_len`]。
//!
//! 从映射起点按 2 MiB 块连续映射，覆盖所有内核 `PT_LOAD` 段（含 `.init.*`）和整个 `BootInfo`。
//! 高地址窗口内的每个块须完全位于本核私有 RAM 内，覆盖 `BootInfo` 的块须可写。
//! 末尾的 2 MiB 映射块可能顺带覆盖首个用户任务的部分或全部物理页。
//! 首个用户任务的用户态映射由内核根据 [`BootInfo::root_task`] 建立。
//! [`RootTaskImage::stack`] 描述用户栈的虚拟区间和权限，内核为该区间分配物理页。
//!
//! `TTBR1` 页表紧接内核装载基址之前，依次为一页 PGD、P 页 PUD 和 M 页 PMD。
//! P 为入口映射字节数除以 512 GiB 向上取整，M 为同一字节数除以 1 GiB 向上取整。
//! 两套页表及 `BootInfo` 的总大小须能放入 32 MiB 前缀。
//! `TTBR0` 页表从 [`BootInfo::idmap_pgd`] 到 `TTBR1` 的 PGD 起点，
//! 包含一页 PGD，以及本核私有 RAM 每命中一个 512 GiB 窗口所需的一页 PUD。
//! 低地址恒等映射只使用 1 GiB PUD 块，每段私有 RAM 的两端向外取整。
//! 同块内可能还有其他核的 RAM、共享 RAM、设备或空洞。
//! 内核通过此映射访问和分配私有 RAM 时，须遵守 [`BootInfo::private_ram`] 的精确边界。
//!
//! 进入内核时，`TTBR0_EL1` 仍指向加载器的页表。内核接管高地址栈和异常向量后，
//! 将 [`BootInfo::idmap_pgd`] 安装到本核 `TTBR0_EL1` 并完成本地 TLB 同步。
//! 内核安装自己的 `TTBR1` 并回到高地址后，停用低地址页表遍历，清空 `TTBR0_EL1`。
//! 电源恢复使用内核分配的恒等页表。完成地址翻译切换和本地 TLB 同步后，
//! 两套交接页表已不再使用。各核须保留自己的恢复页表和恢复现场。
//!
//! ## 逐核交接与回收
//!
//! 1. 主核在放行目标从核前准备好该核的内核映像、首个用户任务、`BootInfo`，
//!    以及交接后仍需使用的页表。共享应用包须在第一个从核放行前准备完毕。
//! 2. 加载器将从核的状态初始化为 [`KernelBootStatus::PENDING`]。
//!    从核完成内核页表、运行状态、根任务和所需恢复页表的初始化后，
//!    通过 [`BootInfo::report_kernel_status`] 发布 [`KernelBootStatus::ACK`]。
//!    从核通过同一字段上报配置校验、内存登记和内核建表错误。
//! 3. 主核以 `Acquire` 读到 ACK 后，以 `Release` 写入 [`KernelBootStatus::RELEASED`]，
//!    结束对该从核启动块的访问，再放行下一个从核。
//!    从核以 `Acquire` 确认该状态后，加载器不再持有其启动块。
//!    双方须以一致的 Normal 内存和共享属性访问状态字段。
//!    收到错误码或等待超时都会终止交接。主核在从核全部确认后进入内核，
//!    本核的状态初始化为 `RELEASED`。
//! 4. 启动分配须跳过内核映像、`BootInfo`、两套交接页表和根任务映像。
//!    启动块的物理起点等于 [`BootInfo::kernel_phys_base`] 减去 [`BootInfo::byte_len`]，
//!    头部和尾随表止于 [`BootInfo::idmap_pgd`]。
//!    内核完成启动分配并读完启动信息后，解除启动块、交接页表和初始化段的物理保留，
//!    再为根任务发放 Untyped。根任务进入用户态后可使用这些能力分配内存。
//!    仍在使用的 [`BootInfo::app_package`] 须留在共享 RAM 中。
//!    主核完成本核的栈、异常向量和页表切换后，可以回收加载器映像及其页表页。

#![no_std]
#![allow(internal_features)]
#![feature(const_heap, const_trait_impl, core_intrinsics)]

mod bootinfo;
mod config;
mod descriptor;
mod entry;
mod irqchip;
mod layout;
mod mmio;
mod paging;
mod psci;

pub use bootinfo::{
    BootCpu, BootInfo, ImageRegion, KernelBootStatus, Result, RootTaskImage, RootTaskStack,
};
pub use config::{
    BootConfig, counter_frequency, pa_range, validate_boot_config, validate_counter_frequency,
};
pub use descriptor::{
    DESC_AF, DESC_BLOCK, DESC_CONT, DESC_DEVICE_NGNRE, DESC_INNER_SHAREABLE, DESC_NORMAL,
    DESC_NORMAL_NC, DESC_PXN, DESC_TABLE, DESC_TYPE_MASK, DESC_UXN, DESC_VALID, MAIR_ATTR,
};
pub use entry::{CURRENT_EL_EL2, PSR_EL1H_MASKED, SCTLR_EL2_INITIAL};
pub use irqchip::{FIRST_PPI, FIRST_SPI, GicV2Config, GicV3Config, IrqchipConfig, MAX_GIC_IRQS};
pub use layout::{
    KERNEL_LINK_BASE, KERNEL_OFFSET, KERNEL_RESUME_FIELD, KERNEL_STACK_SIZE, KERNEL_WINDOW_BASE,
    LOADER_STACK_SIZE, ROOT_TASK_STACK_SIZE, USER_LINK_BASE, USER_STACK_TOP,
};
pub use mmio::{MmioRanges, const_mmio_table};
pub use moa_elf::SegmentFlags;
pub use paging::{
    PAGE_SIZE, PGD_SIZE, PMD_CONT_SIZE, PMD_SIZE, PT_ENTRIES, PUD_SIZE, TCR_EPD0, TCR_EPD1,
};
pub use psci::{PSCI_0_2, PsciConduit, PsciFunction};
