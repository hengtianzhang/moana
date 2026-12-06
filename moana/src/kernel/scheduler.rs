// SPDX-License-Identifier: Apache-2.0
//! 本核的调度状态、按优先级索引的就绪队列和域时间表。

use core::mem;

use moa_boot::BootInfo;

use super::DomainEntry;
use super::queue::{ReadyQueue, ReleaseQueue};

/// 本核调度队列的域容量。
const MAX_DOMAINS: usize = BootInfo::MAX_DOMAINS as usize;

/// 快速 IPC 先查当前域和就绪组摘要。调度出口使用时间记账和预算释放状态。
#[derive(Debug)]
#[repr(C)]
pub(crate) struct Scheduler {
    pub(crate) ready_groups: [u8; MAX_DOMAINS],
    pub(crate) domain: u8,
    pub(crate) reschedule: bool,
    pub(crate) domain_count: u32,
    pub(crate) now: u64,
    pub(crate) release: ReleaseQueue,
    pub(crate) pending_yields: usize,
    pub(crate) domain_deadline: u64,
    /// 已整组接入就绪队列的最后一个补充时刻。
    pub(crate) released_through: u64,
}

impl Scheduler {
    pub(super) const fn new() -> Self {
        Self {
            ready_groups: [0; MAX_DOMAINS],
            domain: 0,
            reschedule: false,
            domain_count: BootInfo::MAX_DOMAINS,
            now: 0,
            release: ReleaseQueue::EMPTY,
            pending_yields: 0,
            domain_deadline: u64::MAX,
            released_through: 0,
        }
    }
}

/// 每个域的优先级位图和 FIFO。空域的快速查询只访问调度器中的摘要。
#[derive(Debug)]
#[repr(C, align(32))]
pub(crate) struct ReadyQueues {
    pub(crate) bitmap: [[u64; 4]; MAX_DOMAINS],
    pub(crate) queues: [[ReadyQueue; 256]; MAX_DOMAINS],
}

impl ReadyQueues {
    pub(super) const fn new() -> Self {
        // SAFETY: 位图的零值表示空组。队列仅含两个可空裸指针与零大小的链接标记。
        unsafe { mem::zeroed() }
    }
}

/// 域切换时读取的时间表、循环起点及当前位置。
#[derive(Debug)]
pub(crate) struct DomainSchedule {
    pub(crate) entries: [DomainEntry; 16],
    pub(crate) start: usize,
    pub(crate) index: usize,
}

impl DomainSchedule {
    pub(super) const fn new() -> Self {
        let mut entries = [DomainEntry::EMPTY; 16];
        entries[0] = DomainEntry { domain: 0, duration: u64::MAX };
        Self { entries, start: 0, index: 0 }
    }
}
