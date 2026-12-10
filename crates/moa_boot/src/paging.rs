// SPDX-License-Identifier: Apache-2.0
//! 加载器和内核共用的 `AArch64` 页表尺寸与翻译控制位。

use moa_sizes::Sizes;

const PTE_SIZE: u64 = size_of::<u64>() as u64;

/// 阶段一地址翻译的页粒度，单位为字节。
pub const PAGE_SIZE: u64 = u64::SZ_4K;
/// 一张完整页表的描述符数量。
pub const PT_ENTRIES: usize = (PAGE_SIZE / PTE_SIZE) as usize;

/// 单个 PMD 表项覆盖的字节数，也是 PMD 块大小。
pub const PMD_SIZE: u64 = PAGE_SIZE * PT_ENTRIES as u64;
/// 单个 PUD 表项覆盖的字节数，也是 PUD 块大小。
pub const PUD_SIZE: u64 = PMD_SIZE * PT_ENTRIES as u64;
/// 单个 PGD 表项覆盖的字节数。
pub const PGD_SIZE: u64 = PUD_SIZE * PT_ENTRIES as u64;

/// 使用连续提示的一组 16 个 PMD 块覆盖的字节数。
pub const PMD_CONT_SIZE: u64 = 16 * PMD_SIZE;

/// `TCR_EL1.EPD0` 置位后禁止通过 `TTBR0_EL1` 遍历页表。
pub const TCR_EPD0: u64 = 1 << 7;
/// `TCR_EL1.EPD1` 置位后禁止通过 `TTBR1_EL1` 遍历页表。
pub const TCR_EPD1: u64 = 1 << 23;
