// SPDX-License-Identifier: Apache-2.0
//! 单核心调度、按到期时间排列的释放队列及域窗口。

use core::ptr;

use moa_time::{NSEC_PER_SEC, Tick, TickRate, TimeNs};
use moa_uapi::{FaultLabel, MessageInfo};

use super::KernelState;
use crate::config::KernelConfig;
use crate::object::{SchedContext, Tcb, ThreadState};

#[derive(Clone, Copy, Debug)]
pub(crate) struct DomainEntry {
    pub(crate) domain: u8,
    pub(crate) duration: u64,
}

impl DomainEntry {
    pub(crate) const EMPTY: Self = Self { domain: 0, duration: 0 };
}

impl KernelState {
    pub(crate) const fn tick_rate<C: KernelConfig>() -> TickRate {
        const { TickRate::new(C::COUNTER_FREQUENCY_HZ).expect("COUNTER_FREQUENCY_HZ must be nonzero") }
    }

    pub(crate) fn nanos_to_ticks<C: KernelConfig>(nanos: TimeNs, round_up: bool) -> Option<u64> {
        let ticks = if round_up {
            Self::tick_rate::<C>().nanos_to_ticks_ceil(nanos)
        } else {
            Self::tick_rate::<C>().nanos_to_ticks_floor(nanos)
        }?;
        (ticks.value() <= u64::MAX / 4).then_some(ticks.value())
    }

    const fn max_reply_ticks<C: KernelConfig>() -> u128 {
        u64::MAX as u128 * C::COUNTER_FREQUENCY_HZ as u128 / NSEC_PER_SEC as u128
    }

    #[inline(always)]
    pub(crate) unsafe fn account<C: KernelConfig>(&mut self, current: *mut Tcb, now: u64) -> bool {
        let elapsed = now.saturating_sub(self.sched.accounted_at);
        self.sched.accounted_at = now;
        if current.is_null() || elapsed == 0 {
            return false;
        }
        // SAFETY: 入口已保存当前线程现场，SC 和线程仅由本核访问。
        unsafe {
            let sc = (*current).sc;
            if !sc.is_null() && (*sc).charge(elapsed) {
                self.budget_exhausted::<C>(current, sc, now);
                return true;
            }
        }
        false
    }

    #[inline(never)]
    unsafe fn budget_exhausted<C: KernelConfig>(
        &mut self,
        current: *mut Tcb,
        sc: *mut SchedContext,
        now: u64,
    ) {
        // SAFETY: 记账入口保活当前线程和 SC，并已结算本次用量。
        unsafe {
            self.sched.reschedule = true;
            self.refresh_sc(current, sc);
            if (*sc).period != 0 {
                let thread = current;
                let sc = (*thread).sc;
                if (*thread).state == ThreadState::Runnable
                    && !sc.is_null()
                    && (*sc).period != 0
                    && (*sc).length != 0
                    && !(*sc).ready(now)
                    && let Some(endpoint) = (*thread).fault_endpoint(FaultLabel::Timeout)
                {
                    let ticks = &(*sc).consumed;
                    let nanos = if *ticks > Self::max_reply_ticks::<C>() {
                        TimeNs::from(u64::MAX)
                    } else {
                        Self::reply_nanos::<C>(ticks)
                    };
                    self.remove_release(thread);
                    self.raise_timeout(thread, endpoint, (*sc).badge, nanos);
                }
            }
        }
    }

    /// 处理定时器到期，结算实际运行量并选择下一线程。
    ///
    /// # Safety
    ///
    /// 异常入口须保存当前线程，所有调度对象须地址稳定并由本核独占。
    pub(crate) unsafe fn tick<C: KernelConfig>(&mut self, current: *mut Tcb, now: u64) -> *mut Tcb {
        // SAFETY: 调用者提供与普通异常入口相同的对象有效性保证。
        unsafe { self.finish_schedule::<C>(current, now) }
    }

    pub(crate) unsafe fn finish_schedule<C: KernelConfig>(
        &mut self,
        current: *mut Tcb,
        now: u64,
    ) -> *mut Tcb {
        // SAFETY: 统一调度出口串行维护运行、释放和域队列。
        unsafe {
            self.account::<C>(current, now);
            if self.sched.domains.deadline != u64::MAX && now >= self.sched.domains.deadline {
                self.advance_domain();
            }
            if !self.sched.release.waiting.head.is_null()
                && (*self.sched.release.waiting.head).release_at <= now
            {
                self.release_due(now);
            }
            let selected = self.schedule(current);
            if !selected.is_null() {
                let sc = (*selected).sc;
                if selected != current && !(*sc).sporadic() {
                    (*sc).unblock(now);
                }
                self.complete_yield::<C>(selected);
            }
            selected
        }
    }

    pub(crate) unsafe fn yield_budget(&mut self, thread: *mut Tcb) {
        // SAFETY: syscall 已完成时间结算，thread 属于本实例。
        unsafe {
            let sc = (*thread).sc;
            if !sc.is_null() {
                (*sc).surrender();
                if (*sc).period == 0
                    && (*sc).ready(self.sched.accounted_at)
                    && !(*thread).queued
                    && self.sched.ready.groups[usize::from(self.sched.domains.current)] == 0
                {
                    // 本核没有其他就绪线程，轮转后当前 SC 已取得完整的新时间片。
                    return;
                }
                self.refresh_sc(thread, sc);
            }
            self.sched.reschedule = true;
        }
    }

    /// 下一个预算、释放或域窗口截止时刻。
    ///
    /// # Safety
    ///
    /// 当前线程及释放队列须由本核独占且链接有效。
    pub(crate) unsafe fn next_deadline(&self, current: *mut Tcb) -> Option<Tick> {
        let mut deadline = self.sched.domains.deadline;
        // SAFETY: 调用者保证所有队列和 SC 有效。
        unsafe {
            if !current.is_null() {
                let sc = (*current).sc;
                if !sc.is_null() && (*sc).length != 0 {
                    let head = &*(*sc).refills.add((*sc).head);
                    deadline = deadline.min(self.sched.accounted_at.saturating_add(head.amount));
                }
            }
            if !self.sched.release.waiting.head.is_null() {
                deadline = deadline.min((*self.sched.release.waiting.head).release_at);
            }
        }
        (deadline != u64::MAX).then_some(Tick::from(deadline))
    }

    pub(crate) unsafe fn bind_sc(
        &mut self,
        current: *mut Tcb,
        sc: *mut SchedContext,
        thread: *mut Tcb,
    ) {
        // SAFETY: 双方已验证无冲突，不改变显式挂起或 IPC 等待状态。
        unsafe {
            (*sc).owner = thread;
            (*thread).sc = sc;
            if (*sc).sporadic() && thread != current {
                (*sc).unblock(self.sched.accounted_at);
            }
            self.refresh_sc(current, sc);
        }
    }

    pub(crate) unsafe fn unbind_sc_thread(&mut self, sc: *mut SchedContext) {
        // SAFETY: 删除队列节点在清除 SC 指针之前完成。
        unsafe {
            let thread = (*sc).owner;
            if !thread.is_null() {
                self.remove_release(thread);
                self.dequeue_ready(thread);
                (*thread).sc = ptr::null_mut();
                (*sc).owner = ptr::null_mut();
            }
        }
    }

    pub(crate) unsafe fn refresh_sc(&mut self, current: *mut Tcb, sc: *mut SchedContext) {
        // SAFETY: SC 及其 owner 属于同一内核，链接稳定。
        unsafe {
            let thread = (*sc).owner;
            if thread.is_null() {
                return;
            }
            self.remove_release(thread);
            if (*thread).state != ThreadState::Runnable || (*sc).length == 0 {
                self.dequeue_ready(thread);
                return;
            }
            if (*sc).ready(self.sched.accounted_at) {
                if thread != current {
                    self.enqueue_ready(thread);
                }
                return;
            }
            self.queue_refill(thread, sc);
        }
    }

    pub(super) unsafe fn queue_refill(&mut self, thread: *mut Tcb, sc: *mut SchedContext) {
        unsafe {
            self.dequeue_ready(thread);
            let deadline = (*(*sc).refills.add((*sc).head)).ready;
            self.insert_release(thread, deadline);
        }
    }

    pub(crate) const fn switch_domain(&mut self, index: usize) {
        let domain = self.sched.domains.entries[index].domain;
        let duration = self.sched.domains.entries[index].duration;
        self.sched.domains.current = domain;
        self.sched.domains.index = index;
        self.sched.domains.deadline = self.sched.accounted_at.saturating_add(duration);
        self.sched.reschedule = true;
    }

    const fn advance_domain(&mut self) {
        let next = self.sched.domains.index + 1;
        let index = if next >= self.sched.domains.entries.len()
            || self.sched.domains.entries[next].duration == 0
        {
            self.sched.domains.start
        } else {
            next
        };
        self.switch_domain(index);
    }

    /// 将不超过 `MAX_REPLY_TICKS` 的计数换算为一个消息字的纳秒数。
    fn reply_nanos<C: KernelConfig>(ticks: &u128) -> TimeNs {
        if let Ok(ticks) = u64::try_from(*ticks) {
            return Self::tick_rate::<C>().ticks_to_nanos_floor(Tick::from(ticks)).unwrap();
        }
        // 仅高于 1 GHz 的计数器可能在一次回复内表示超过 u64::MAX 的 tick。
        let nanos =
            u64::try_from(ticks * u128::from(NSEC_PER_SEC) / u128::from(C::COUNTER_FREQUENCY_HZ))
                .unwrap();
        TimeNs::from(nanos)
    }

    pub(crate) unsafe fn consumed_ns<C: KernelConfig>(sc: *mut SchedContext) -> TimeNs {
        // SAFETY: SC 有效并由本核独占；分段读取保留超出返回值的计数。
        unsafe {
            let ticks = (*sc).consumed.min(Self::max_reply_ticks::<C>());
            (*sc).consumed -= ticks;
            Self::reply_nanos::<C>(&ticks)
        }
    }

    pub(crate) unsafe fn cancel_yield(&mut self, thread: *mut Tcb) {
        // SAFETY: 延期读取的两端在拆除引用前均有效。
        unsafe {
            if (*thread).yield_to.is_null() {
                return;
            }
            (*(*thread).yield_to).yield_from = ptr::null_mut();
            self.sched.pending_yields -= 1;
            (*thread).yield_to = ptr::null_mut();
            (*thread).yield_reply = false;
        }
    }

    pub(crate) unsafe fn complete_yield<C: KernelConfig>(&mut self, thread: *mut Tcb) {
        // SAFETY: 读取用量后先写回复，再移除延期引用。
        unsafe {
            let sc = (*thread).yield_to;
            if sc.is_null() {
                return;
            }
            let consumed = Self::consumed_ns::<C>(sc);
            if (*thread).yield_reply {
                (*thread).frame.user.x[0] = 0;
                (*thread).frame.user.x[1] = MessageInfo::new(0, 1).value();
                (*thread).frame.user.x[2] = consumed.value();
            }
            self.cancel_yield(thread);
        }
    }

    pub(crate) unsafe fn forget_sc<C: KernelConfig>(&mut self, sc: *mut SchedContext) {
        // SAFETY: 对象销毁前清除释放队列及所有延期引用。
        unsafe {
            self.unbind_sc_thread(sc);
            if !(*sc).notification.is_null() {
                (*(*sc).notification).sc = ptr::null_mut();
                (*sc).notification = ptr::null_mut();
            }
            if !(*sc).reply.is_null() {
                (*(*sc).reply).sc = ptr::null_mut();
                (*sc).reply = ptr::null_mut();
            }
            if !(*sc).yield_from.is_null() {
                self.complete_yield::<C>((*sc).yield_from);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    mod config {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/board.rs"));
    }

    use core::{array, ptr};

    use config::TestBoard;
    use moa_time::{Tick, TimeNs};

    use super::{DomainEntry, SchedContext, Tcb, ThreadState};
    use crate::kernel::KernelState;
    use crate::object::{Notification, Refill, Reply};

    #[test]
    fn consumed_time_preserves_ticks_beyond_one_reply() {
        let mut refills = [Refill::EMPTY; 2];

        let narrow = u64::MAX / 1_000_000_000;
        let maximum = u64::MAX / 16;
        // SAFETY: 本测试独占 SC 和其存储，连续两次读取同一累计值。
        unsafe {
            let mut sc = SchedContext::new(refills.as_mut_ptr(), 2);
            for ticks in [narrow, narrow + 1, maximum, maximum + 3] {
                sc.consumed = u128::from(ticks);
                assert_eq!(
                    KernelState::consumed_ns::<TestBoard<62_500_000>>(&raw mut sc),
                    TimeNs::from(ticks.min(maximum) * 16)
                );
                assert_eq!(
                    KernelState::consumed_ns::<TestBoard<62_500_000>>(&raw mut sc),
                    TimeNs::from(ticks.saturating_sub(maximum) * 16)
                );
                assert_eq!(sc.consumed, 0);
            }
        }
    }

    #[test]
    fn wide_consumption_at_high_frequency_preserves_the_excess() {
        let max = u128::from(u64::MAX);
        let mut refills = [Refill::EMPTY; 2];
        // SAFETY: 本测试独占 SC 和它的补给队列。
        unsafe {
            let mut sc = SchedContext::new(refills.as_mut_ptr(), 2);
            for ticks in [max + 1, 2 * max - 1, 2 * max, 2 * max + 1, u128::MAX] {
                let expected = u64::try_from(ticks / 2).unwrap_or(u64::MAX);
                sc.consumed = ticks;
                assert_eq!(
                    KernelState::consumed_ns::<TestBoard<2_000_000_000>>(&raw mut sc),
                    TimeNs::from(expected)
                );
                assert_eq!(sc.consumed, ticks.saturating_sub(2 * max));
            }
        }
    }

    #[test]
    fn current_keeps_equal_priority_cpu_until_slice_expiry() {
        let mut first = Tcb::STOPPED;
        let mut second = Tcb::STOPPED;
        let mut first_refills = [Refill::EMPTY; 2];
        let mut second_refills = [Refill::EMPTY; 2];
        let mut kernel = KernelState::test_storage();
        // SAFETY: 测试对象均在栈上稳定存活，调度器独占所有链接。
        unsafe {
            let mut first_sc = SchedContext::new(first_refills.as_mut_ptr(), 2);
            let mut second_sc = SchedContext::new(second_refills.as_mut_ptr(), 2);
            first_sc.configure_refills(0, 10, 0, 2, false);
            second_sc.configure_refills(0, 10, 0, 2, false);
            kernel.bind_sc(ptr::null_mut(), &raw mut first_sc, &raw mut first);
            kernel.bind_sc(ptr::null_mut(), &raw mut second_sc, &raw mut second);
            first.state = ThreadState::Runnable;
            kernel.make_ready(&raw mut second);
            assert_eq!(kernel.finish_schedule::<TestBoard>(&raw mut first, 3), &raw mut first);
            assert_eq!(kernel.finish_schedule::<TestBoard>(&raw mut first, 10), &raw mut second);
            assert_eq!(first_sc.consumed, 10);
            assert_eq!(second_sc.consumed, 0);
        }
    }

    #[test]
    fn release_queue_preserves_equal_deadlines_when_reordered_or_cancelled() {
        let mut kernel = KernelState::test_storage();
        let mut threads: [Tcb; 5] = array::from_fn(|_| Tcb::STOPPED);
        let mut refills = [[Refill::EMPTY; 2]; 5];
        // SAFETY: 线程、SC 与补充数组在队列排空前保持地址稳定。
        unsafe {
            let mut contexts = refills.each_mut().map(|r| SchedContext::new(r.as_mut_ptr(), 2));
            for (i, deadline) in [30, 20, 10, 20, 30].into_iter().enumerate() {
                contexts[i].configure_refills(deadline, 1, 100, 2, false);
                threads[i].state = ThreadState::Runnable;
                kernel.bind_sc(ptr::null_mut(), &raw mut contexts[i], &raw mut threads[i]);
            }
            assert_eq!(kernel.next_deadline(ptr::null_mut()), Some(Tick::from(10)));
            kernel.unbind_sc_thread(&raw mut contexts[4]);
            assert_eq!(kernel.sched.release.waiting.tail, &raw mut threads[0]);
            contexts[0].configure_refills(20, 1, 100, 2, false);
            kernel.refresh_sc(ptr::null_mut(), &raw mut contexts[0]);
            for (index, deadline) in [(2, 10), (1, 20), (3, 20), (0, 20)] {
                let first = kernel.sched.release.waiting.head;
                assert_eq!(first, &raw mut threads[index]);
                assert!((*first).release_links.previous.is_null());
                assert_eq!(kernel.next_deadline(ptr::null_mut()), Some(Tick::from(deadline)));
                kernel.remove_release(first);
            }
            assert_eq!(kernel.sched.release.waiting.head, ptr::null_mut());
            assert_eq!(kernel.sched.release.waiting.tail, ptr::null_mut());
            assert_eq!(kernel.next_deadline(ptr::null_mut()), None);
        }
    }

    #[test]
    fn exhausted_budget_releases_and_yield_does_not_count_as_execution() {
        let mut thread = Tcb::STOPPED;
        let mut refills = [Refill::EMPTY; 2];
        let mut kernel = KernelState::test_storage();
        // SAFETY: SC 数组和线程保持地址稳定，所有入口时间单调。
        unsafe {
            let mut sc = SchedContext::new(refills.as_mut_ptr(), 2);
            sc.configure_refills(0, 10, 100, 2, false);
            kernel.bind_sc(ptr::null_mut(), &raw mut sc, &raw mut thread);
            thread.state = ThreadState::Runnable;
            kernel.account::<TestBoard>(&raw mut thread, 3);
            kernel.yield_budget(&raw mut thread);
            assert!(kernel.finish_schedule::<TestBoard>(&raw mut thread, 3).is_null());
            assert_eq!(sc.consumed, 3);
            assert_eq!(kernel.next_deadline(ptr::null_mut()), Some(Tick::from(100)));
            assert!(kernel.tick::<TestBoard>(ptr::null_mut(), 99).is_null());
            assert_eq!(kernel.tick::<TestBoard>(ptr::null_mut(), 100), &raw mut thread);
        }
    }

    #[test]
    fn domain_windows_keep_independent_ready_queues() {
        let mut first = Tcb::STOPPED;
        let mut second = Tcb::STOPPED;
        second.domain = 1;
        let mut first_refills = [Refill::EMPTY; 2];
        let mut second_refills = [Refill::EMPTY; 2];
        let mut kernel = KernelState::test_storage();
        // SAFETY: 两域线程与独立 SC 在测试期间有效。
        unsafe {
            let mut first_sc = SchedContext::new(first_refills.as_mut_ptr(), 2);
            let mut second_sc = SchedContext::new(second_refills.as_mut_ptr(), 2);
            first_sc.configure_refills(0, 100, 0, 2, false);
            second_sc.configure_refills(0, 100, 0, 2, false);
            kernel.bind_sc(ptr::null_mut(), &raw mut first_sc, &raw mut first);
            kernel.bind_sc(ptr::null_mut(), &raw mut second_sc, &raw mut second);
            kernel.sched.domains.entries[0] = DomainEntry { domain: 0, duration: 10 };
            kernel.sched.domains.entries[1] = DomainEntry { domain: 1, duration: 20 };
            kernel.switch_domain(0);
            kernel.make_ready(&raw mut first);
            kernel.make_ready(&raw mut second);
            assert_eq!(kernel.sched.ready.queues[0][0].head, &raw mut first);
            assert_eq!(kernel.sched.ready.queues[1][0].head, &raw mut second);
            assert_eq!(kernel.finish_schedule::<TestBoard>(ptr::null_mut(), 0), &raw mut first);
            assert_eq!(kernel.tick::<TestBoard>(&raw mut first, 10), &raw mut second);
            assert_eq!(kernel.tick::<TestBoard>(&raw mut second, 30), &raw mut first);
            assert_eq!(first_sc.consumed, 10);
            assert_eq!(second_sc.consumed, 20);
        }
    }

    #[test]
    fn deleting_sc_clears_bindings_and_completes_pending_consumption() {
        let mut owner = Tcb::STOPPED;
        let mut waiter = Tcb::STOPPED;
        let mut notification = Notification::new();
        let mut reply = Reply::new();
        let mut refills = [Refill::EMPTY; 2];
        let mut kernel = KernelState::test_storage();
        // SAFETY: 构造一条有效的 SC 绑定和延期读取链，删除发生在对象销毁之前。
        unsafe {
            let mut sc = SchedContext::new(refills.as_mut_ptr(), 2);
            sc.configure_refills(0, 10, 100, 2, false);
            kernel.bind_sc(ptr::null_mut(), &raw mut sc, &raw mut owner);
            sc.notification = &raw mut notification;
            notification.sc = &raw mut sc;
            sc.reply = &raw mut reply;
            reply.sc = &raw mut sc;
            sc.consumed = 7;
            waiter.yield_to = &raw mut sc;
            waiter.yield_reply = true;
            sc.yield_from = &raw mut waiter;
            kernel.sched.pending_yields = 1;
            kernel.forget_sc::<TestBoard>(&raw mut sc);
            assert!(owner.sc.is_null());
            assert!(notification.sc.is_null());
            assert!(reply.sc.is_null());
            assert!(waiter.yield_to.is_null());
            assert_eq!(kernel.sched.pending_yields, 0);
            assert_eq!(waiter.frame.user.x[2], 7);
        }
    }

    #[test]
    fn sched_durations_round_to_ticks_and_respect_the_refill_limit() {
        {
            let narrow = u64::MAX / 62_500_000;
            for nanos in [0, 1, 16, 17, narrow, narrow + 1, u64::MAX] {
                assert_eq!(
                    KernelState::nanos_to_ticks::<TestBoard<62_500_000>>(
                        TimeNs::from(nanos),
                        false
                    ),
                    Some(nanos / 16)
                );
                assert_eq!(
                    KernelState::nanos_to_ticks::<TestBoard<62_500_000>>(TimeNs::from(nanos), true),
                    Some(nanos.div_ceil(16))
                );
            }
        }
        assert_eq!(
            KernelState::nanos_to_ticks::<TestBoard>(TimeNs::from(u64::MAX / 4), true),
            Some(u64::MAX / 4)
        );
        assert_eq!(
            KernelState::nanos_to_ticks::<TestBoard>(TimeNs::from(u64::MAX / 4 + 1), false),
            None
        );
    }
}
