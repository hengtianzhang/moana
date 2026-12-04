// SPDX-License-Identifier: Apache-2.0
//! 固定容量的 MCS 补充环；合并只能推迟预算，不能提前释放。

use super::{Refill, SchedulingContext};

impl SchedulingContext {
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
        unsafe { self.refills.add(self.refill_index(self.length - 1)) }
    }

    unsafe fn pop_refill(&mut self) -> Refill {
        // SAFETY: 调用方保证环非空且独占访问。
        unsafe {
            let refill = *self.refills.add(self.head);
            self.head = self.next_refill(self.head);
            self.length -= 1;
            refill
        }
    }

    unsafe fn append_refill(&mut self, refill: Refill) {
        // SAFETY: 调用方保证环至少有一个空槽。
        unsafe {
            *self.refills.add(self.refill_index(self.length)) = refill;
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

    pub(crate) unsafe fn configure_refills(
        &mut self,
        now: u64,
        budget: u64,
        period: u64,
        capacity: usize,
        preserve: bool,
    ) {
        // SAFETY: 调用方已校验预算与容量，并已结算旧 SC。
        unsafe {
            let initial = if preserve && self.length != 0 {
                let head = &*self.refills.add(self.head);
                Refill { ready: head.ready.max(now), amount: head.amount.min(budget) }
            } else {
                Refill { ready: now, amount: budget }
            };
            self.head = 0;
            self.length = 1;
            self.set_capacity(capacity);
            self.period = period;
            *self.refills = initial;
            if period == 0 {
                self.append_refill(Refill {
                    ready: initial.ready,
                    amount: budget - initial.amount,
                });
            } else if initial.amount < budget {
                self.append_refill(Refill {
                    ready: initial.ready.saturating_add(period),
                    amount: budget - initial.amount,
                });
            }
        }
    }

    #[inline(always)]
    pub(crate) unsafe fn charge(&mut self, usage: u64) -> bool {
        if self.length == 0 || usage == 0 {
            return false;
        }
        self.consumed = self.consumed.saturating_add(u128::from(usage));
        // SAFETY: SC 已配置且独占；使用后的预算回到同一固定容量环。
        unsafe {
            if self.period == 0 {
                let head = &mut *self.refills;
                let tail = &mut *self.refills.add(1);
                if usage >= head.amount {
                    let budget = head.amount + tail.amount;
                    let remaining = (usage - head.amount) % budget;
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
    unsafe fn charge_periodic(&mut self, mut usage: u64) -> bool {
        // SAFETY: 周期 SC 拥有非空且独占的补充环。
        unsafe {
            let exhausted = usage >= (*self.refills.add(self.head)).amount;
            while usage != 0 {
                let head = &*self.refills.add(self.head);
                // 单项环可整批推进，避免迟到的中断产生逐周期循环。
                if self.length == 1 && usage >= head.amount {
                    let amount = head.amount;
                    let periods = usage / amount;
                    (*self.refills.add(self.head)).ready =
                        head.ready.saturating_add(self.period.saturating_mul(periods));
                    usage %= amount;
                    continue;
                }
                let used = usage.min(head.amount);
                let replenishment =
                    Refill { ready: head.ready.saturating_add(self.period), amount: used };
                if used == head.amount {
                    self.pop_refill();
                } else {
                    let current = &mut *self.refills.add(self.head);
                    current.amount -= used;
                    current.ready = current.ready.saturating_add(used);
                }
                self.schedule_used(replenishment);
                usage -= used;
            }
            exhausted
        }
    }

    pub(crate) unsafe fn unblock(&mut self, now: u64) {
        if self.period == 0 || self.length == 0 {
            return;
        }
        // SAFETY: 调用者保持独占，合并只针对当前已可运行的连续预算。
        unsafe {
            if !self.ready(now) {
                return;
            }
            (*self.refills.add(self.head)).ready = now;
            while self.length > 1 {
                let head = &*self.refills.add(self.head);
                let next = &*self.refills.add(self.next_refill(self.head));
                if next.ready > head.ready.saturating_add(head.amount) {
                    break;
                }
                self.pop_refill();
                let merged = &mut *self.refills.add(self.head);
                merged.ready = head.ready;
                merged.amount += head.amount;
            }
        }
    }

    pub(crate) unsafe fn surrender(&mut self) {
        if self.length == 0 {
            return;
        }
        // SAFETY: 放弃预算不是实际消耗，不增加 consumed。
        unsafe {
            if self.period == 0 {
                // 轮转 SC 始终由当前时间片和已用部分两个补充项组成。
                let tail = self.tail_refill();
                (*self.refills.add(self.head)).amount += (*tail).amount;
                (*tail).amount = 0;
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
    use super::{Refill, SchedulingContext};

    impl SchedulingContext {
        pub(crate) unsafe fn budget(&self) -> u64 {
            let mut sum = 0;
            // SAFETY: 只读取环的有效项。
            unsafe {
                for offset in 0..self.length {
                    sum += (*self.refills.add(self.refill_index(offset))).amount;
                }
            }
            sum
        }
    }

    #[test]
    fn split_full_ring_and_overrun_conserve_budget() {
        let mut storage = [Refill::EMPTY; 2];
        // SAFETY: 存储地址在整个测试期间稳定且由一个 SC 独占。
        unsafe {
            let mut sc = SchedulingContext::new(storage.as_mut_ptr(), storage.len());
            sc.configure_refills(0, 10, 100, 2, false);
            assert!(!sc.charge(3));
            sc.unblock(50);
            assert!(!sc.charge(3));
            assert_eq!(sc.budget(), 10);
            assert_eq!(storage[sc.head], Refill { ready: 53, amount: 4 });
            assert_eq!(storage[(sc.head + 1) % 2], Refill { ready: 147, amount: 6 });
            assert!(sc.charge(18));
            assert_eq!(sc.budget(), 10);
            assert_eq!(sc.consumed, 24);
            assert!(!sc.ready(100));
            assert!(sc.length <= 2);
        }
    }

    #[test]
    fn active_reconfigure_keeps_depleted_head_and_delays_added_bandwidth() {
        let mut storage = [Refill::EMPTY; 4];
        // SAFETY: 数组覆盖两种配置的容量，SC 独占环。
        unsafe {
            let mut sc = SchedulingContext::new(storage.as_mut_ptr(), storage.len());
            sc.configure_refills(0, 10, 100, 4, false);
            sc.charge(8);
            sc.configure_refills(8, 20, 200, 2, true);
            assert_eq!(sc.budget(), 20);
            assert_eq!(storage[0], Refill { ready: 8, amount: 2 });
            assert_eq!(storage[1], Refill { ready: 208, amount: 18 });
            sc.surrender();
            assert_eq!(sc.consumed, 8);
            assert!(!sc.ready(207));
            assert!(sc.ready(208));
        }
    }

    #[test]
    fn round_robin_tracks_usage_without_period_throttling() {
        let mut storage = [Refill::EMPTY; 2];
        // SAFETY: 与构造 SC 相同的独占存储保证。
        unsafe {
            let mut sc = SchedulingContext::new(storage.as_mut_ptr(), storage.len());
            sc.configure_refills(0, 10, 0, 2, false);
            assert!(!sc.charge(3));
            assert_eq!(storage[0].amount, 7);
            assert!(sc.charge(18));
            assert_eq!(storage[0].amount, 9);
            assert_eq!(sc.budget(), 10);
            sc.surrender();
            assert_eq!(storage[0].amount, 10);
            assert_eq!(sc.consumed, 21);
        }
    }
}
