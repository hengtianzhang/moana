// SPDX-License-Identifier: Apache-2.0
//! 本核的调度状态、按优先级索引的就绪队列和域时间表。

use core::mem;

use moa_boot::BootInfo;
use moa_sizes::Sizes;
use moa_time::Tick;

use super::DomainEntry;
use super::queue::{ReadyQueue, Release, ThreadQueue};

/// 本核调度队列的域容量。
const MAX_DOMAINS: usize = BootInfo::MAX_DOMAINS as usize;

/// 每个域的优先级位图和 FIFO。空域的快速查询只访问调度器中的摘要。
#[derive(Debug)]
#[repr(C, align(32))]
pub(crate) struct ReadyQueues {
    /// 每组 64 个优先级，一位对应一个就绪队列。
    pub(crate) bitmap: [[u64; 4]; MAX_DOMAINS],
    /// 一位对应一组优先级，置位表示该组至少有一个非空队列。
    pub(crate) groups: [u8; MAX_DOMAINS],
    pub(crate) queues: [[ReadyQueue; 256]; MAX_DOMAINS],
}

impl ReadyQueues {
    const fn new() -> Self {
        // SAFETY: 两层位图的零值都表示空。队列只含两个可空指针与零大小的标记。
        unsafe { mem::zeroed() }
    }
}

const _: () = {
    assert!(align_of::<ReadyQueues>() >= usize::SZ_32);
    assert!(moa_align::is_aligned(mem::offset_of!(ReadyQueues, bitmap), usize::SZ_32));
    assert!(moa_align::is_aligned(mem::offset_of!(ReadyQueues, queues), usize::SZ_16));
};

/// 按补充时刻排列的预算等待组，以及到期处理进度。
#[derive(Debug)]
pub(crate) struct ReleaseQueue {
    pub(crate) waiting: ThreadQueue<Release>,
    /// 上一次批量释放处理到的计数器时刻。
    pub(crate) released_through: Tick,
}

impl ReleaseQueue {
    const fn new() -> Self {
        Self { waiting: ThreadQueue::EMPTY, released_through: Tick::ZERO }
    }
}

/// 有效域数量、当前运行窗口和域轮转表。
#[derive(Debug)]
pub(crate) struct DomainSchedule {
    /// 启动配置允许的调度域数量。
    pub(crate) count: u32,
    /// 当前运行窗口对应的域编号。
    pub(crate) current: u8,
    /// 当前运行窗口的绝对截止时刻。
    pub(crate) deadline: Tick,
    pub(crate) entries: [DomainEntry; 16],
    /// 时间表循环时返回的下标。
    pub(crate) start: usize,
    /// 当前运行窗口在时间表中的下标。
    pub(crate) index: usize,
}

impl DomainSchedule {
    const fn new() -> Self {
        let mut entries = [DomainEntry::EMPTY; 16];
        entries[0] = DomainEntry { domain: 0, duration: Tick::MAX };
        Self {
            count: BootInfo::MAX_DOMAINS,
            current: 0,
            deadline: Tick::MAX,
            entries,
            start: 0,
            index: 0,
        }
    }
}

/// 本核的调度状态、就绪队列与域时间表。
#[derive(Debug)]
#[repr(C)]
pub(crate) struct Scheduler {
    /// 上一次 CPU 时间记账的计数器时刻。
    pub(crate) accounted_at: Tick,
    /// 是否需要重新选择运行线程。
    pub(crate) reschedule: bool,
    /// 本核待完成的延期 `YieldTo` 请求数。
    pub(crate) pending_yields: usize,
    /// 各域的就绪队列及其优先级位图。
    pub(crate) ready: ReadyQueues,
    /// 等待补充 CPU 预算的线程组及到期处理进度。
    pub(crate) release: ReleaseQueue,
    /// 调度域轮转表和当前运行窗口。
    pub(crate) domains: DomainSchedule,
}

impl Scheduler {
    pub(super) const fn new() -> Self {
        Self {
            accounted_at: Tick::ZERO,
            reschedule: false,
            pending_yields: 0,
            ready: ReadyQueues::new(),
            release: ReleaseQueue::new(),
            domains: DomainSchedule::new(),
        }
    }
}
