// SPDX-License-Identifier: Apache-2.0
//! memblock 物理区间表。

use moa_uapi::{PhysAddr, PhysRange};

use super::error::{MemBlockError, Result};

const INIT_MEMBLOCK_REGIONS: usize = 32;

/// 按物理地址升序排列的区间表。
#[derive(Debug)]
pub struct MemBlockType {
    cnt: usize,
    total_size: u64,
    regions: [PhysRange; INIT_MEMBLOCK_REGIONS],
}

impl MemBlockType {
    /// 创建空区间表。
    pub const fn new() -> Self {
        Self { cnt: 0, total_size: 0, regions: [PhysRange::new(0, 0); INIT_MEMBLOCK_REGIONS] }
    }

    /// 已登记的区间数。
    pub const fn cnt(&self) -> usize {
        self.cnt
    }

    pub(super) const fn is_full(&self) -> bool {
        self.cnt == self.regions.len()
    }

    /// 已登记区间的总字节数。
    pub const fn total_size(&self) -> u64 {
        self.total_size
    }

    /// 已登记的区间，按物理起始地址升序排列。
    pub const fn regions(&self) -> &[PhysRange] {
        self.regions.split_at(self.cnt).0
    }

    /// 二分查找包含物理地址的区间，返回它在 `regions()` 中的下标。
    pub const fn find(&self, addr: PhysAddr) -> Option<usize> {
        let addr = addr.value();
        let mut lo = 0;
        let mut hi = self.cnt;
        while lo < hi {
            let mid = usize::midpoint(lo, hi);
            let range = &self.regions[mid];
            if addr < range.start.value() {
                hi = mid;
            } else if addr >= range.end.value() {
                lo = mid + 1;
            } else {
                return Some(mid);
            }
        }
        None
    }

    /// 判断给定物理区间是否与已登记区间相交。空区间和仅端点相接的区间返回 `false`。
    pub fn overlaps(&self, range: &PhysRange) -> bool {
        if range.is_empty() {
            return false;
        }
        let regions = self.regions();
        let first = regions.partition_point(|r| r.end <= range.start);
        regions.get(first).is_some_and(|r| r.start < range.end)
    }

    /// 登记物理区间，合并相邻或重叠的区间，重叠字节只计一次。
    ///
    /// # Errors
    /// 区间为空或需要新增表项且表已满时返回错误。
    #[moa_sec_macros::init]
    pub fn add_range(&mut self, range: &PhysRange) -> Result<()> {
        if range.is_empty() {
            return Err(MemBlockError::InvalidRange);
        }

        let regions = self.regions();
        let first = regions.partition_point(|r| r.end < range.start);
        let mut next = first;
        let mut range = *range;
        let mut merged_bytes = 0;
        for old in &regions[first..] {
            if old.start > range.end {
                break;
            }
            range.start = range.start.min(old.start);
            range.end = range.end.max(old.end);
            merged_bytes += old.end.value() - old.start.value();
            next += 1;
        }

        let merged = next - first;
        if merged == 0 && self.is_full() {
            return Err(MemBlockError::RegionsFull);
        }
        if merged != 1 {
            self.regions.copy_within(next..self.cnt, first + 1);
        }
        self.regions[first] = range;
        self.cnt = self.cnt - merged + 1;
        self.total_size += range.end.value() - range.start.value() - merged_bytes;
        Ok(())
    }

    /// 移除与给定区间重叠的部分，保留两侧的剩余区间。没有交集时直接成功。
    ///
    /// # Errors
    /// 区间为空，或表已满且需要把一个区间拆成两段时返回错误。
    #[moa_sec_macros::init]
    pub fn remove_range(&mut self, range: &PhysRange) -> Result<()> {
        if range.is_empty() {
            return Err(MemBlockError::InvalidRange);
        }

        let regions = self.regions();
        let first = regions.partition_point(|r| r.end <= range.start);
        let mut next = first;
        let mut removed_bytes = 0;
        for old in &regions[first..] {
            if old.start >= range.end {
                break;
            }
            let start = old.start.max(range.start);
            let end = old.end.min(range.end);
            removed_bytes += end.value() - start.value();
            next += 1;
        }
        if first == next {
            return Ok(());
        }

        let left = PhysRange { start: regions[first].start, end: range.start };
        let right = PhysRange { start: range.end, end: regions[next - 1].end };
        // 用两侧非空的剩余区间替换已命中的表项，然后接上原表尾部。
        let tail = first + usize::from(!left.is_empty()) + usize::from(!right.is_empty());
        let new_cnt = tail + (self.cnt - next);
        if new_cnt > self.regions.len() {
            return Err(MemBlockError::RegionsFull);
        }
        if tail != next {
            self.regions.copy_within(next..self.cnt, tail);
        }
        if !left.is_empty() {
            self.regions[first] = left;
        }
        if !right.is_empty() {
            self.regions[tail - 1] = right;
        }
        self.cnt = new_cnt;
        self.total_size -= removed_bytes;
        Ok(())
    }
}
