// SPDX-License-Identifier: Apache-2.0
//! 从本核私有 RAM 中分配启动内存。

use moa_align::{align_down, align_up};
use moa_boot::PhysRange;
use moa_uapi::PhysAddr;

use super::error::{MemBlockError, Result};
use super::region::MemBlockType;

/// 本核的启动内存分配器。分配范围为 `memory` 扣除 `reserved`。
#[derive(Debug)]
pub struct Memblock {
    memory: MemBlockType,
    reserved: MemBlockType,
    device: MemBlockType,
    share: MemBlockType,
    bottom_up: bool,
}

impl Memblock {
    /// 创建空分配器，默认从低地址开始分配。
    pub const fn new() -> Self {
        Self {
            memory: MemBlockType::new(),
            reserved: MemBlockType::new(),
            device: MemBlockType::new(),
            share: MemBlockType::new(),
            bottom_up: true,
        }
    }

    /// 本核可用于分配的私有 RAM。
    pub const fn memory(&self) -> &MemBlockType {
        &self.memory
    }

    /// 已保留的区间，包括启动期间分配的内存。
    pub const fn reserved(&self) -> &MemBlockType {
        &self.reserved
    }

    /// 设备 MMIO 区间。
    pub const fn device(&self) -> &MemBlockType {
        &self.device
    }

    /// 共享 RAM 区间。
    pub const fn share(&self) -> &MemBlockType {
        &self.share
    }

    /// 设置分配方向。`true` 从低地址开始，`false` 从高地址开始。
    pub const fn set_bottom_up(&mut self, bottom_up: bool) {
        self.bottom_up = bottom_up;
    }

    /// 登记可分配的私有 RAM。
    ///
    /// # Errors
    /// 区间为空、与设备或共享 RAM 重叠，或区间表容量不足时返回错误。
    #[moa_sec_macros::init]
    pub fn add_memory(&mut self, range: PhysRange) -> Result<()> {
        if self.device.overlaps(range) || self.share.overlaps(range) {
            return Err(MemBlockError::InvalidRange);
        }
        self.memory.add_range(range)
    }

    /// 登记设备 MMIO。
    ///
    /// # Errors
    /// 区间为空、与私有或共享 RAM 重叠，或区间表容量不足时返回错误。
    #[moa_sec_macros::init]
    pub fn add_device(&mut self, range: PhysRange) -> Result<()> {
        if self.memory.overlaps(range) || self.share.overlaps(range) {
            return Err(MemBlockError::InvalidRange);
        }
        self.device.add_range(range)
    }

    /// 登记共享 RAM。
    ///
    /// # Errors
    /// 区间为空、与私有 RAM 或设备重叠，或区间表容量不足时返回错误。
    #[moa_sec_macros::init]
    pub fn add_share(&mut self, range: PhysRange) -> Result<()> {
        if self.memory.overlaps(range) || self.device.overlaps(range) {
            return Err(MemBlockError::InvalidRange);
        }
        self.share.add_range(range)
    }

    /// 保留已占用的物理区间，使后续分配跳过它。
    ///
    /// # Errors
    /// 区间为空或保留表容量不足时返回错误。
    #[moa_sec_macros::init]
    pub fn reserve(&mut self, range: PhysRange) -> Result<()> {
        self.reserved.add_range(range)
    }

    /// 撤销与给定物理区间重叠的保留记录，可以只释放原保留区间的一部分。
    ///
    /// # Errors
    /// 区间为空，或保留表已满且需要把一段拆成两段时返回错误。
    #[moa_sec_macros::init]
    pub fn free(&mut self, range: PhysRange) -> Result<()> {
        self.reserved.remove_range(range)
    }

    /// 在启动段回收前，按物理地址升序遍历私有 RAM 扣除保留区后的全部字节区间。
    #[moa_sec_macros::init]
    pub fn free_ranges(&self) -> impl DoubleEndedIterator<Item = PhysRange> {
        self.gaps().map(|(gap, _)| gap)
    }

    /// 从私有 RAM 分配并保留 `size` 字节，返回按 `align` 对齐的物理起始地址。
    /// 保留表已满时，按分配方向选择能与已有保留段合并的地址。
    ///
    /// # Errors
    /// 大小为零、对齐不是非零的 2 的幂、连续空闲空间不足或保留表容量不足时返回错误。
    #[moa_sec_macros::init]
    pub fn alloc(&mut self, size: u64, align: u64) -> Result<PhysAddr> {
        if size == 0 || !align.is_power_of_two() {
            return Err(MemBlockError::InvalidRange);
        }
        let addr = self.find_free(size, align)?;
        self.reserve(PhysRange::from(addr, size))?;
        Ok(addr)
    }

    #[moa_sec_macros::init]
    fn find_free(&self, size: u64, align: u64) -> Result<PhysAddr> {
        let reserved = self.reserved.regions();
        let full = self.reserved.is_full();
        let mut error = MemBlockError::NoMemory;
        let mut gaps = self.gaps();
        while let Some((gap, i)) = if self.bottom_up { gaps.next() } else { gaps.next_back() } {
            let Some(limit) = gap.end.value().checked_sub(size) else { continue };
            let last = align_down(limit, align);
            if last < gap.start.value() {
                continue;
            }
            let first = align_up(gap.start.value(), align);
            let preferred = if self.bottom_up { first } else { last };
            if !full {
                return Ok(PhysAddr::from(preferred));
            }

            // 表已满时，只有紧接左侧保留段或恰好止于右侧保留段的分配能够登记。
            let joins_left = reserved[..i].last().is_some_and(|r| r.end.value() == first);
            let joins_right = reserved.get(i).is_some_and(|r| r.start.value() == last + size);
            let start = match (joins_left, joins_right) {
                (true, true) => preferred,
                (true, false) => first,
                (false, true) => last,
                (false, false) => {
                    error = MemBlockError::RegionsFull;
                    continue;
                },
            };
            return Ok(PhysAddr::from(start));
        }
        Err(error)
    }

    /// 返回每个空隙及其右侧保留段的下标。右侧没有保留段时，下标等于保留段总数。
    #[moa_sec_macros::init]
    fn gaps(&self) -> impl DoubleEndedIterator<Item = (PhysRange, usize)> {
        let reserved = self.reserved.regions();
        self.memory.regions().iter().flat_map(move |ram| {
            let first = reserved.partition_point(|r| r.end <= ram.start);
            let next = reserved.partition_point(|r| r.start < ram.end);
            (first..=next).filter_map(move |i| {
                let start = if i == first { ram.start } else { reserved[i - 1].end };
                let end = if i == next { ram.end } else { reserved[i].start };
                (start < end).then_some((PhysRange { start, end }, i))
            })
        })
    }
}
