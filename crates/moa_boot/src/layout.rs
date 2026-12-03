// SPDX-License-Identifier: Apache-2.0
//! 加载器、内核和链接器共用的启动地址与栈大小。

use moa_sizes::Sizes;

/// 48 位地址翻译下，`TTBR0` 和 `TTBR1` 各自覆盖的字节数。
const VA_WINDOW_SIZE: u64 = 1 << 48;

/// 各核 `TTBR1` 入口映射的固定虚拟起点为 `0xffff_0000_0000_0000`。
pub const KERNEL_WINDOW_BASE: u64 = VA_WINDOW_SIZE.wrapping_neg();
/// 内核装载位置相对于入口映射起点的偏移。
pub const KERNEL_OFFSET: u64 = u64::SZ_32M;
/// 所有内核共用的链接虚拟基址。
pub const KERNEL_LINK_BASE: u64 = KERNEL_WINDOW_BASE + KERNEL_OFFSET;
/// 内核镜像头中恢复入口偏移字段的位置。字段为小端 u64，相对于镜像起点。
pub const KERNEL_RESUME_FIELD: usize = 8;

/// 用户程序的链接虚拟基址。
pub const USER_LINK_BASE: u64 = u64::SZ_4M;
/// 用户初始栈顶为 `0x0001_0000_0000_0000`，即 48 位 `TTBR0` 低地址空间的排他上界。
pub const USER_STACK_TOP: u64 = VA_WINDOW_SIZE;

/// 加载器每核启动栈的大小，单位为字节。
pub const LOADER_STACK_SIZE: usize = usize::SZ_16K;
/// 每个内核实例的启动栈大小，单位为字节。
pub const KERNEL_STACK_SIZE: usize = usize::SZ_16K;
/// 首个用户任务的初始栈区总大小，包含高地址端的启动信息。
pub const ROOT_TASK_STACK_SIZE: usize = usize::SZ_16K;
