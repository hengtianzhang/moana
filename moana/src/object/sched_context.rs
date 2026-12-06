// SPDX-License-Identifier: Apache-2.0
//! 调度上下文和补充存储。

use core::ptr;

use super::{Notification, Reply, Tcb};

/// 一份到期补充的预算，单位为硬件 tick。
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Refill {
    /// 最早可以使用的时刻。
    pub(crate) ready: u64,
    /// 可使用的预算。
    pub(crate) amount: u64,
}

/// 单核心 MCS 调度上下文。
///
/// 补充数组来自 SC 对象自己的存储，不在 syscall 中申请堆内存。
#[repr(C)]
#[derive(Debug)]
pub(crate) struct SchedulingContext {
    pub(crate) owner: *mut Tcb,
    pub(crate) notification: *mut Notification,
    pub(crate) reply: *mut Reply,
    pub(crate) refills: *mut Refill,
    // 低位记录 sporadic，其余位记录补充环容量。
    refill_config: usize,
    pub(crate) head: usize,
    pub(crate) length: usize,
    pub(crate) period: u64,
    pub(crate) consumed: u128,
    pub(crate) badge: u64,
    pub(crate) yield_from: *mut Tcb,
}

impl SchedulingContext {
    pub(super) const MIN_REFILLS: u64 = 2;

    /// 在调用方提供的补充数组上构造未配置的 SC。
    ///
    /// # Safety
    ///
    /// 数组至少包含两个有效项，并在 SC 的整个使用期间保持独占且地址稳定。
    /// SC 和数组只能由同一内核实例访问。
    pub(crate) const unsafe fn new(refills: *mut Refill, capacity: usize) -> Self {
        Self {
            owner: ptr::null_mut(),
            notification: ptr::null_mut(),
            reply: ptr::null_mut(),
            refills,
            refill_config: capacity << 1,
            head: 0,
            length: 0,
            period: 0,
            consumed: 0,
            badge: 0,
            yield_from: ptr::null_mut(),
        }
    }

    /// 将 SC 的线程绑定交给接收者。尚未绑定线程时，原所有者为空。
    #[inline(always)]
    pub(crate) unsafe fn handoff(sc: *mut Self, from: *mut Tcb, to: *mut Tcb) {
        // SAFETY: 调用方已处理原线程的排队状态，接收者尚未持有 SC。
        unsafe {
            if !from.is_null() {
                (*from).sc = ptr::null_mut();
            }
            (*sc).owner = to;
            (*to).sc = sc;
        }
    }

    pub(super) const fn capacity(&self) -> usize {
        self.refill_config >> 1
    }

    pub(super) const fn set_capacity(&mut self, capacity: usize) {
        self.refill_config = (capacity << 1) | (self.refill_config & 1);
    }

    pub(crate) const fn sporadic(&self) -> bool {
        self.refill_config & 1 != 0
    }

    pub(super) const fn set_sporadic(&mut self, sporadic: bool) {
        self.refill_config = (self.refill_config & !1) | sporadic as usize;
    }

    /// 当前是否存在已经到期的可用预算。
    ///
    /// # Safety
    ///
    /// SC 及补充数组必须满足构造时的有效性和独占访问条件。
    #[inline(always)]
    pub(crate) unsafe fn ready(&self, now: u64) -> bool {
        if self.length == 0 {
            return false;
        }
        // SAFETY: head 由补充队列维护，非空队列保证它落在有效数组中。
        let head = unsafe { &*self.refills.add(self.head) };
        head.ready <= now && head.amount != 0
    }
}

#[cfg(test)]
mod tests {
    use core::mem::size_of;

    use moa_sizes::Sizes;

    use super::{Refill, SchedulingContext};

    impl Refill {
        /// 空补充项。
        pub(crate) const EMPTY: Self = Self { ready: 0, amount: 0 };
    }

    #[test]
    fn minimum_sc_keeps_two_refills_and_preserves_the_sporadic_flag() {
        assert!(size_of::<SchedulingContext>() + 2 * size_of::<Refill>() <= usize::SZ_128);
        let mut storage = [Refill::EMPTY; 2];
        // SAFETY: 两个补充项在此 SC 的使用期间保持独占且地址稳定。
        let mut sc = unsafe { SchedulingContext::new(storage.as_mut_ptr(), storage.len()) };
        sc.set_sporadic(true);
        sc.set_capacity(storage.len());
        assert!(sc.sporadic());
        sc.set_sporadic(false);
        assert_eq!(sc.capacity(), 2);
    }
}
