// SPDX-License-Identifier: Apache-2.0
//! memblock 操作的错误和结果类型。

use core::result;

use moa_boot::KernelBootStatus;

/// 启动期物理内存登记和分配错误。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MemBlockError {
    /// 区间为空、内存类别冲突，或分配大小、对齐无效。
    InvalidRange,
    /// 登记或拆分区间所需的表项超过容量。
    RegionsFull,
    /// 可分配 RAM 中没有满足大小和对齐要求的连续空闲区间。
    NoMemory,
}

impl From<MemBlockError> for KernelBootStatus {
    fn from(_: MemBlockError) -> Self {
        Self::MEMBLOCK_FAILED
    }
}

/// memblock 操作的结果。
pub(crate) type Result<T> = result::Result<T, MemBlockError>;
