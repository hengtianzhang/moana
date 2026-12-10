// SPDX-License-Identifier: Apache-2.0
//! 本核调度状态、统一调度出口与跨队列操作。

use moa_time::Tick;

use super::domain::DomainSchedule;
use super::ready::ReadyQueues;
use super::release::ReleaseQueue;
use crate::config::KernelConfig;
use crate::kernel::KernelState;
use crate::object::{Tcb, ThreadState};

/// 本核的调度状态、就绪队列与域时间表。
#[derive(Debug)]
#[repr(C)]
pub(crate) struct Scheduler {
    /// 上一次 CPU 时间记账的计数器时刻。
    pub(crate) accounted_at: Tick,
    /// 是否需要重新选择运行线程。
    pub(crate) reschedule: bool,
    /// 各域的就绪队列及其优先级位图。
    pub(crate) ready: ReadyQueues,
    /// 等待补充 CPU 预算的线程组及到期处理进度。
    pub(crate) release: ReleaseQueue,
    /// 调度域轮转表和当前运行窗口。
    pub(crate) domains: DomainSchedule,
}

impl Scheduler {
    pub(crate) const fn new() -> Self {
        Self {
            accounted_at: Tick::ZERO,
            reschedule: false,
            ready: ReadyQueues::new(),
            release: ReleaseQueue::new(),
            domains: DomainSchedule::new(),
        }
    }

    /// 释放队列和域时间表中最近的截止点。
    #[inline(always)]
    pub(crate) fn wall_deadline(&self) -> Tick {
        self.domains.deadline.min(self.release.deadline())
    }

    #[inline(always)]
    pub(crate) fn deadline_with_budget(&self, amount: Tick) -> Tick {
        self.wall_deadline().min(self.accounted_at.saturating_add(amount))
    }
}

impl KernelState {
    /// 结算实际运行量，返回下一线程及定时器截止点。
    ///
    /// # Safety
    ///
    /// 异常入口须保存当前线程，所有调度对象须地址稳定并由本核独占。
    pub(crate) unsafe fn finish_schedule<C: KernelConfig>(
        &mut self,
        current: *mut Tcb,
        now: Tick,
    ) -> (*mut Tcb, Tick) {
        // SAFETY: 先结算本次运行量，再推进队列并选取线程。
        unsafe {
            self.account::<C>(current, now);
            self.schedule_accounted::<C>(current, now)
        }
    }

    /// 已按 `now` 结算运行量后，返回选中的线程及定时器截止点。
    pub(crate) unsafe fn schedule_accounted<C: KernelConfig>(
        &mut self,
        current: *mut Tcb,
        now: Tick,
    ) -> (*mut Tcb, Tick) {
        // SAFETY: 统一调度出口串行维护运行、释放和域队列。
        unsafe {
            if self.sched.domains.deadline != Tick::MAX && now >= self.sched.domains.deadline {
                self.advance_domain();
            }
            if self.sched.release.is_due(now) {
                self.sched.release.release_due(&mut self.sched.ready, now);
            }
            let selected = self.schedule(current);
            if selected.is_null() {
                return (selected, self.sched.wall_deadline());
            }
            // 调度器只选择持有已配置且到期预算的线程。
            let sc = (*selected).sc;
            if selected != current && !(*sc).refills.sporadic() {
                (*sc).refills.unblock(now);
            }
            Self::complete_yield::<C>(selected);
            (selected, self.sched.deadline_with_budget((*sc).refills.front().amount))
        }
    }

    /// 当前线程能直接继续时，返回其下一个预算、释放或域窗口截止时刻。
    ///
    /// # Safety
    /// 调用方已结算预算，线程、SC 和调度队列必须有效并由本核独占。
    #[inline(always)]
    pub(crate) unsafe fn continuation_deadline(&self, thread: &Tcb) -> Option<Tick> {
        if self.sched.reschedule
            || thread.state != ThreadState::Runnable
            || thread.queued
            || !thread.yield_to.is_null()
            || thread.domain != self.sched.domains.current
            || !self.highest_priority(thread.priority)
        {
            return None;
        }
        // SAFETY: 调用方保活线程和绑定的 SC，本核独占补充队列。
        let sc = unsafe { thread.sc.as_ref() }?;
        if !sc.refills.is_configured() {
            return None;
        }
        // SAFETY: 已核对 SC 的补充队列已配置。
        let head = unsafe { sc.refills.front() };
        let now = self.sched.accounted_at;
        if head.ready > now {
            return None;
        }
        let deadline = self.sched.deadline_with_budget(head.amount);
        (deadline > now).then_some(deadline)
    }

    /// 下一个预算、释放或域窗口截止时刻。无截止点时返回 `Tick::MAX`。
    ///
    /// # Safety
    ///
    /// 当前线程及释放队列须由本核独占且链接有效。
    pub(crate) unsafe fn next_deadline(&self, current: *mut Tcb) -> Tick {
        // SAFETY: 调用者保证所有队列和 SC 有效。
        unsafe {
            if !current.is_null() {
                let sc = (*current).sc;
                if !sc.is_null() && (*sc).refills.is_configured() {
                    return self.sched.deadline_with_budget((*sc).refills.front().amount);
                }
            }
        }
        self.sched.wall_deadline()
    }

    /// 选择最高优先级的有预算线程，返回空指针表示本核应进入 idle。
    ///
    /// # Safety
    ///
    /// 当前线程及所有就绪队列、SC 链接必须有效且由本核独占。
    /// 调用前应完成时间记账并处理已经到期的补充。
    pub(crate) unsafe fn schedule(&mut self, current: *mut Tcb) -> *mut Tcb {
        // SAFETY: 调用方保证当前线程和就绪队列有效，队列更新均在本核执行。
        unsafe {
            if !current.is_null() {
                let thread = current;
                let sc = (*thread).sc;
                if !self.sched.reschedule
                    && (*thread).state == ThreadState::Runnable
                    && (*thread).domain == self.sched.domains.current
                    && !sc.is_null()
                    && (*sc).refills.ready(self.sched.accounted_at)
                    && self.highest_priority((*thread).priority)
                {
                    self.dequeue_ready(thread);
                    return thread;
                }
                if self.sched.reschedule {
                    self.enqueue_ready(thread);
                } else {
                    self.enqueue_front(thread);
                }
            }
            self.sched.reschedule = false;
            self.sched.ready.take_highest(self.sched.domains.current)
        }
    }

    /// 当前域所有就绪线程的优先级是否不高于指定值。
    #[inline(always)]
    pub(crate) fn highest_priority(&self, priority: u8) -> bool {
        self.sched.ready.no_higher_priority(self.sched.domains.current, priority)
    }

    /// 把可运行且具有预算的线程加入本核就绪队列。
    ///
    /// # Safety
    ///
    /// 线程和 SC 必须满足本实例的对象有效性要求，不能正在其他内核或队列上运行。
    pub(crate) unsafe fn make_ready(&mut self, thread: *mut Tcb) {
        // SAFETY: 调用方保证线程和 SC 有效，并由本核独占。
        unsafe {
            (*thread).state = ThreadState::Runnable;
            self.enqueue_runnable::<false>(thread);
        }
    }

    /// 把线程插入其所属域的就绪队列尾部。
    ///
    /// # Safety
    ///
    /// 线程及其可达链接必须有效，且由本核独占访问。
    pub(crate) unsafe fn enqueue_ready(&mut self, thread: *mut Tcb) {
        unsafe { self.enqueue::<false>(thread) }
    }

    /// 在活动域首插，其他域仍按 FIFO 尾插。
    pub(crate) unsafe fn enqueue_front(&mut self, thread: *mut Tcb) {
        unsafe { self.enqueue::<true>(thread) }
    }

    #[inline]
    unsafe fn enqueue<const FRONT: bool>(&mut self, thread: *mut Tcb) {
        // SAFETY: 调用者保证线程与队列链接有效，所有更新在本核独占期间执行。
        unsafe {
            if (*thread).queued {
                if (*thread).release_at <= self.sched.release.released_through {
                    if FRONT && (*thread).domain == self.sched.domains.current {
                        self.sched.ready.move_to_front(thread);
                    }
                    return;
                }
                if (*thread).release_at > self.sched.accounted_at {
                    return;
                }
                self.remove_release(thread);
            }
            if (*thread).state == ThreadState::Runnable {
                self.enqueue_runnable::<FRONT>(thread);
            }
        }
    }

    #[inline]
    unsafe fn enqueue_runnable<const FRONT: bool>(&mut self, thread: *mut Tcb) {
        // SAFETY: 调用者已确认线程可运行，且不在就绪或释放队列中。
        unsafe {
            let sc = (*thread).sc;
            if sc.is_null() || !(*sc).refills.is_configured() {
                return;
            }
            let deadline = (*sc).refills.front().ready;
            if deadline > self.sched.accounted_at {
                self.sched.release.insert(thread, deadline);
                return;
            }
            (*thread).queued = true;
            let front = FRONT && (*thread).domain == self.sched.domains.current;
            self.sched.ready.insert(thread, thread, front);
        }
    }

    /// 常数时间移除已排队线程。
    pub(crate) unsafe fn dequeue_ready(&mut self, thread: *mut Tcb) {
        // SAFETY: 调用方保持队列不变量，thread 及双向链接均由本实例独占。
        unsafe {
            if !(*thread).queued || (*thread).release_at > self.sched.release.released_through {
                return;
            }
            self.sched.ready.unlink(thread);
        }
    }

    /// 摘除线程的调度链接，返回它是否在等待预算补充。
    #[inline(always)]
    pub(crate) unsafe fn dequeue_scheduled(&mut self, thread: *mut Tcb) -> bool {
        // SAFETY: 调用方保活线程和队列链接，线程最多属于一个调度队列。
        unsafe {
            let pending = (*thread).release_at > self.sched.release.released_through;
            if pending {
                self.sched.release.unlink(thread);
            } else if (*thread).queued {
                self.sched.ready.unlink(thread);
            }
            pending
        }
    }

    /// 变更线程所属域，并按原来的排队状态重新调度。
    #[inline(always)]
    pub(crate) unsafe fn set_thread_domain(
        &mut self,
        current: *mut Tcb,
        thread: *mut Tcb,
        domain: u8,
    ) {
        // SAFETY: 调用方保证线程和域有效。先从旧域队列摘除，再改域。
        unsafe {
            let pending = self.dequeue_scheduled(thread);
            (*thread).domain = domain;
            if (pending || thread != current) && (*thread).state == ThreadState::Runnable {
                self.enqueue_runnable::<false>(thread);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    mod config {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/board.rs"));
    }

    use core::ptr;

    use config::TestBoard;
    use moa_time::Tick;

    use crate::kernel::KernelState;
    use crate::object::{Refill, SchedContext, Tcb, ThreadState};

    #[test]
    fn current_keeps_equal_priority_cpu_until_slice_expiry() {
        let mut first = Tcb::new();
        let mut second = Tcb::new();
        let mut first_refills = [Refill::EMPTY; 2];
        let mut second_refills = [Refill::EMPTY; 2];
        let mut kernel = KernelState::test_storage();
        // SAFETY: 测试对象均在栈上稳定存活，调度器独占所有链接。
        unsafe {
            let mut first_sc = SchedContext::new(first_refills.as_mut_ptr(), 2);
            let mut second_sc = SchedContext::new(second_refills.as_mut_ptr(), 2);
            first_sc.refills.configure(Tick::ZERO, Tick::from(10), Tick::ZERO, 2, false, false);
            second_sc.refills.configure(Tick::ZERO, Tick::from(10), Tick::ZERO, 2, false, false);
            kernel.bind_sc(ptr::null_mut(), &raw mut first_sc, &raw mut first);
            kernel.bind_sc(ptr::null_mut(), &raw mut second_sc, &raw mut second);
            first.state = ThreadState::Runnable;
            kernel.make_ready(&raw mut second);
            assert_eq!(
                kernel.finish_schedule::<TestBoard>(&raw mut first, Tick::from(3)),
                (&raw mut first, Tick::from(10))
            );
            assert_eq!(
                kernel.finish_schedule::<TestBoard>(&raw mut first, Tick::from(10)),
                (&raw mut second, Tick::from(20))
            );
            assert_eq!(first_sc.consumed, Tick::from(10));
            assert_eq!(second_sc.consumed, Tick::ZERO);
        }
    }

    #[test]
    fn unrelated_yield_allows_current_thread_to_continue() {
        let mut current = Tcb::new();
        let mut waiter = Tcb::new();
        let mut current_refills = [Refill::EMPTY; 2];
        let mut target_refills = [Refill::EMPTY; 2];
        let mut kernel = KernelState::test_storage();
        // SAFETY: 线程、SC 和延期读取链接在检查期间有效。
        unsafe {
            let mut running = SchedContext::new(current_refills.as_mut_ptr(), 2);
            running.refills.configure(Tick::ZERO, Tick::from(10), Tick::ZERO, 2, false, false);
            kernel.bind_sc(&raw mut current, &raw mut running, &raw mut current);
            current.state = ThreadState::Runnable;
            let mut target = SchedContext::new(target_refills.as_mut_ptr(), 2);
            waiter.yield_to = &raw mut target;
            target.yield_from = &raw mut waiter;
            assert_eq!(kernel.continuation_deadline(&current), Some(Tick::from(10)));
            assert_eq!(target.yield_from, &raw mut waiter);
        }
    }
}
