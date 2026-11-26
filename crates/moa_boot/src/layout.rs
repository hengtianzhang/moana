// SPDX-License-Identifier: Apache-2.0
//! 加载器、内核和链接器共用的启动地址布局。

use moa_sizes::Sizes;

/// 各核 `TTBR1` 入口映射的固定虚拟起点。
pub const KERNEL_WINDOW_BASE: u64 = 0xffff_0000_0000_0000;
/// 内核装载位置相对于入口映射起点的偏移。
pub const KERNEL_OFFSET: u64 = u64::SZ_32M;
/// 所有内核共用的链接虚拟基址。
pub const KERNEL_LINK_BASE: u64 = KERNEL_WINDOW_BASE + KERNEL_OFFSET;
