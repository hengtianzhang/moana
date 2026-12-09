// SPDX-License-Identifier: Apache-2.0
//! 固定容量的 MCS 补充环；合并只能推迟预算，不能提前释放。

use moa_time::Tick;

/// 一份到期补充的预算，单位为硬件 tick。
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Refill {
    /// 最早可以使用的时刻。
    pub(crate) ready: Tick,
    /// 可使用的预算。
    pub(crate) amount: Tick,
}

/// 固定容量的预算补充环。补充项存放在调度上下文头部之后。
///
/// 已配置的环首始终有正预算。轮转模式的第二项记录已用部分，允许为零。
#[repr(C)]
#[derive(Debug)]
pub(crate) struct RefillQueue {
    entries: *mut Refill,
    // 最低位是 sporadic 标志，其余位是容量。
    config: usize,
    head: usize,
    length: usize,
    // 补充周期以 tick 计。零表示按轮转时间片处理。
    period: Tick,
}

impl RefillQueue {
    /// # Safety
    /// `entries` 指向至少 `capacity` 个槽。环存续期间数组须地址稳定且独占。
    pub(super) const unsafe fn new(entries: *mut Refill, capacity: usize) -> Self {
        Self { entries, config: capacity << 1, head: 0, length: 0, period: Tick::ZERO }
    }

    /// # Safety
    /// `queue` 须已清零且独占，`entries` 须满足 `new` 的存储约束。
    pub(super) const unsafe fn init_zeroed(
        queue: *mut Self,
        entries: *mut Refill,
        capacity: usize,
    ) {
        // SAFETY: 头部其他字段已是零值，调用方保证尾部数组有效。
        unsafe {
            (&raw mut (*queue).entries).write(entries);
            (&raw mut (*queue).config).write(capacity << 1);
        }
    }

    pub(crate) const fn is_configured(&self) -> bool {
        self.length != 0
    }

    pub(crate) const fn is_periodic(&self) -> bool {
        self.period.value() != 0
    }

    const fn capacity(&self) -> usize {
        self.config >> 1
    }

    pub(crate) const fn sporadic(&self) -> bool {
        self.config & 1 != 0
    }

    /// 读取环首记录。
    ///
    /// # Safety
    /// 补充环须已配置，数组须满足构造时的有效性和独占访问条件。
    #[inline(always)]
    pub(crate) unsafe fn front(&self) -> &Refill {
        // SAFETY: 已配置的补充环至少有一条有效记录。
        unsafe { &*self.entries.add(self.head) }
    }

    /// 当前是否存在已经到期的可用预算。
    ///
    /// # Safety
    /// 已配置的补充数组须满足构造时的有效性和独占访问条件。
    #[inline(always)]
    pub(crate) unsafe fn ready(&self, now: Tick) -> bool {
        if !self.is_configured() {
            return false;
        }
        // SAFETY: 补充环已配置，调用方保证数组有效。
        unsafe { self.front() }.ready <= now
    }

    const fn next_refill(&self, index: usize) -> usize {
        if index + 1 == self.capacity() { 0 } else { index + 1 }
    }

    // head 与 offset 均小于容量，物理下标最多绕回一次。
    const fn refill_index(&self, offset: usize) -> usize {
        let index = self.head + offset;
        if index >= self.capacity() { index - self.capacity() } else { index }
    }

    const unsafe fn tail_refill(&self) -> *mut Refill {
        // SAFETY: 非空环的 head 与 length 始终在已配置容量内。
        unsafe { self.entries.add(self.refill_index(self.length - 1)) }
    }

    unsafe fn pop_refill(&mut self) -> Refill {
        // SAFETY: 调用方保证环非空且独占访问。
        unsafe {
            let refill = *self.entries.add(self.head);
            self.head = self.next_refill(self.head);
            self.length -= 1;
            refill
        }
    }

    unsafe fn append_refill(&mut self, refill: Refill) {
        // SAFETY: 调用方保证环至少有一个空槽。
        unsafe {
            *self.entries.add(self.refill_index(self.length)) = refill;
            self.length += 1;
        }
    }

    unsafe fn schedule_used(&mut self, refill: Refill) {
        // SAFETY: 所有操作均保持环容量与预算总量不变量。
        unsafe {
            if self.length == 0 {
                self.append_refill(refill);
                return;
            }
            let tail = &mut *self.tail_refill();
            if tail.ready.saturating_add(tail.amount) >= refill.ready {
                tail.amount += refill.amount;
            } else if self.length < self.capacity() {
                self.append_refill(refill);
            } else {
                tail.ready = refill.ready - tail.amount;
                tail.amount += refill.amount;
            }
        }
    }

    /// 配置补充环并返回环首预算的可用时刻。
    ///
    /// # Safety
    /// `budget` 须大于零，`capacity` 须在已分配的槽数内且至少为二。
    /// `preserve` 为真时，环须已配置并已结算旧预算。
    pub(crate) unsafe fn configure(
        &mut self,
        now: Tick,
        budget: Tick,
        period: Tick,
        capacity: usize,
        sporadic: bool,
        preserve: bool,
    ) -> Tick {
        // SAFETY: 调用方已校验预算与容量，并已结算旧 SC。
        unsafe {
            let initial = if preserve {
                let head = self.front();
                Refill { ready: head.ready.max(now), amount: head.amount.min(budget) }
            } else {
                Refill { ready: now, amount: budget }
            };
            self.head = 0;
            self.config = (capacity << 1) | usize::from(sporadic);
            self.period = period;
            *self.entries = initial;
            self.length = if period == Tick::ZERO || initial.amount < budget {
                self.entries.add(1).write(Refill {
                    ready: initial.ready.saturating_add(period),
                    amount: budget - initial.amount,
                });
                2
            } else {
                1
            };
            initial.ready
        }
    }

    #[inline(always)]
    pub(super) unsafe fn charge(&mut self, usage: Tick) -> bool {
        // SAFETY: 补充环已配置且用量非零，使用后的预算回到同一环。
        unsafe {
            if self.period == Tick::ZERO {
                let head = &mut *self.entries;
                let tail = &mut *self.entries.add(1);
                if usage >= head.amount {
                    let budget = head.amount + tail.amount;
                    let remaining = Tick::from((usage - head.amount).value() % budget.value());
                    head.amount = budget - remaining;
                    tail.amount = remaining;
                    return true;
                }
                head.amount -= usage;
                tail.amount += usage;
                return false;
            }
            self.charge_periodic(usage)
        }
    }

    #[inline(never)]
    unsafe fn charge_periodic(&mut self, mut usage: Tick) -> bool {
        // SAFETY: 周期 SC 拥有非空且独占的补充环。
        unsafe {
            let exhausted = usage >= (*self.entries.add(self.head)).amount;
            loop {
                let head = &*self.entries.add(self.head);
                // 单项环可整批推进，避免迟到的中断产生逐周期循环。
                if self.length == 1 && usage >= head.amount {
                    let amount = head.amount;
                    let periods = usage.value() / amount.value();
                    (*self.entries.add(self.head)).ready =
                        head.ready.saturating_add(self.period.saturating_mul(periods));
                    usage = Tick::from(usage.value() % amount.value());
                } else {
                    let used = usage.min(head.amount);
                    let replenishment =
                        Refill { ready: head.ready.saturating_add(self.period), amount: used };
                    if used == head.amount {
                        self.pop_refill();
                    } else {
                        let current = &mut *self.entries.add(self.head);
                        current.amount -= used;
                        current.ready = current.ready.saturating_add(used);
                    }
                    self.schedule_used(replenishment);
                    usage -= used;
                }
                if usage == Tick::ZERO {
                    return exhausted;
                }
            }
        }
    }

    pub(crate) unsafe fn unblock(&mut self, now: Tick) {
        if !self.is_periodic() {
            return;
        }
        // SAFETY: 非零周期只存在于已配置的环中，调用方独占补充数组。
        unsafe {
            if self.front().ready > now {
                return;
            }
            (*self.entries.add(self.head)).ready = now;
            while self.length > 1 {
                let head = &*self.entries.add(self.head);
                let next = &*self.entries.add(self.next_refill(self.head));
                if next.ready > head.ready.saturating_add(head.amount) {
                    break;
                }
                self.pop_refill();
                let merged = &mut *self.entries.add(self.head);
                merged.ready = head.ready;
                merged.amount += head.amount;
            }
        }
    }

    /// # Safety
    /// 补充环须已配置，调用方须独占有效的补充数组。
    pub(crate) unsafe fn surrender(&mut self) {
        // SAFETY: 调用方独占补充环，且环非空。
        unsafe {
            if self.period == Tick::ZERO {
                // 轮转 SC 始终由当前时间片和已用部分两个补充项组成。
                let used = &mut *self.entries.add(1);
                (*self.entries).amount += used.amount;
                used.amount = Tick::ZERO;
            } else {
                let mut refill = self.pop_refill();
                refill.ready = refill.ready.saturating_add(self.period);
                self.schedule_used(refill);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use moa_sizes::Sizes;
    use moa_time::Tick;

    use super::{Refill, RefillQueue};
    use crate::object::SchedContext;

    impl Refill {
        /// 空补充项。
        pub(crate) const EMPTY: Self = Self { ready: Tick::ZERO, amount: Tick::ZERO };
    }

    impl RefillQueue {
        unsafe fn budget(&self) -> Tick {
            let mut sum = Tick::ZERO;
            // SAFETY: 只读取环的有效项。
            unsafe {
                for offset in 0..self.length {
                    sum += (*self.entries.add(self.refill_index(offset))).amount;
                }
            }
            sum
        }
    }

    #[test]
    fn configure_updates_capacity_and_sporadic_flag_together() {
        assert!(size_of::<SchedContext>() + 2 * size_of::<Refill>() <= usize::SZ_128);
        let mut storage = [Refill::EMPTY; 4];
        // SAFETY: 数组覆盖两种配置的容量，SC 独占环。
        unsafe {
            let mut sc = SchedContext::new(storage.as_mut_ptr(), storage.len());
            sc.refills.configure(Tick::ZERO, Tick::from(10), Tick::from(100), 4, true, false);
            assert!(sc.refills.sporadic());
            assert_eq!(sc.refills.capacity(), 4);
            assert_eq!(sc.refills.length, 1);
            sc.refills.configure(Tick::ZERO, Tick::from(10), Tick::ZERO, 2, false, false);
            assert!(!sc.refills.sporadic());
            assert_eq!(sc.refills.capacity(), 2);
            assert_eq!(sc.refills.length, 2);
        }
    }

    #[test]
    fn split_full_ring_and_overrun_conserve_budget() {
        let mut storage = [Refill::EMPTY; 2];
        // SAFETY: 存储地址在整个测试期间稳定且由一个 SC 独占。
        unsafe {
            let mut sc = SchedContext::new(storage.as_mut_ptr(), storage.len());
            sc.refills.configure(Tick::ZERO, Tick::from(10), Tick::from(100), 2, false, false);
            assert!(!sc.charge(Tick::from(3)));
            sc.refills.unblock(Tick::from(50));
            assert!(!sc.charge(Tick::from(3)));
            assert_eq!(sc.refills.budget(), Tick::from(10));
            assert_eq!(storage[sc.refills.head], Refill {
                ready: Tick::from(53),
                amount: Tick::from(4)
            });
            assert_eq!(storage[(sc.refills.head + 1) % 2], Refill {
                ready: Tick::from(147),
                amount: Tick::from(6)
            });
            assert!(sc.charge(Tick::from(18)));
            assert_eq!(sc.refills.budget(), Tick::from(10));
            assert_eq!(sc.consumed, Tick::from(24));
            assert!(!sc.refills.ready(Tick::from(100)));
            assert!(sc.refills.length <= 2);
        }
    }

    #[test]
    fn active_reconfigure_keeps_depleted_head_and_delays_added_bandwidth() {
        let mut storage = [Refill::EMPTY; 4];
        // SAFETY: 数组覆盖两种配置的容量，SC 独占环。
        unsafe {
            let mut sc = SchedContext::new(storage.as_mut_ptr(), storage.len());
            sc.refills.configure(Tick::ZERO, Tick::from(10), Tick::from(100), 4, false, false);
            sc.charge(Tick::from(8));
            let ready = sc.refills.configure(
                Tick::from(8),
                Tick::from(20),
                Tick::from(200),
                2,
                false,
                true,
            );
            assert_eq!(ready, Tick::from(8));
            assert_eq!(sc.refills.budget(), Tick::from(20));
            assert_eq!(storage[0], Refill { ready: Tick::from(8), amount: Tick::from(2) });
            assert_eq!(storage[1], Refill { ready: Tick::from(208), amount: Tick::from(18) });
            sc.refills.surrender();
            assert_eq!(sc.consumed, Tick::from(8));
            assert!(!sc.refills.ready(Tick::from(207)));
            assert!(sc.refills.ready(Tick::from(208)));
        }
    }

    #[test]
    fn round_robin_tracks_usage_without_period_throttling() {
        let mut storage = [Refill::EMPTY; 2];
        // SAFETY: 与构造 SC 相同的独占存储保证。
        unsafe {
            let mut sc = SchedContext::new(storage.as_mut_ptr(), storage.len());
            sc.refills.configure(Tick::ZERO, Tick::from(10), Tick::ZERO, 2, false, false);
            assert!(!sc.charge(Tick::from(3)));
            assert_eq!(storage[0].amount, Tick::from(7));
            assert!(sc.charge(Tick::from(18)));
            assert_eq!(storage[0].amount, Tick::from(9));
            assert_eq!(sc.refills.budget(), Tick::from(10));
            sc.refills.surrender();
            assert_eq!(storage[0].amount, Tick::from(10));
            assert_eq!(sc.consumed, Tick::from(21));
        }
    }
}
