// SPDX-License-Identifier: Apache-2.0
//! 按域和优先级索引的就绪队列。

use core::{mem, ptr};

use moa_boot::BootInfo;
use moa_sizes::Sizes;
use moa_time::Tick;

use crate::kernel::queue::ReadyQueue;
use crate::object::Tcb;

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
    pub(super) const fn new() -> Self {
        // SAFETY: 两层位图的零值都表示空。队列只含两个可空指针与零大小的标记。
        unsafe { mem::zeroed() }
    }

    /// 指定域所有就绪线程的优先级是否不高于指定值。
    #[inline(always)]
    pub(super) fn no_higher_priority(&self, domain: u8, priority: u8) -> bool {
        let domain = usize::from(domain);
        let group = usize::from(priority) / 64;
        let groups = self.groups[domain];
        if groups == 0 {
            return true;
        }
        if groups >> (group + 1) != 0 {
            return false;
        }
        let above = u64::MAX.checked_shl(u32::from(priority % 64) + 1).unwrap_or(0);
        self.bitmap[domain][group] & above == 0
    }

    /// 取出指定域中优先级最高且最早入队的线程。
    #[inline]
    pub(super) unsafe fn take_highest(&mut self, domain: u8) -> *mut Tcb {
        let domain = usize::from(domain);
        let groups = self.groups[domain];
        if groups == 0 {
            return ptr::null_mut();
        }
        let group = moa_align::floor_log2(groups) as usize;
        let priority = group * 64 + moa_align::floor_log2(self.bitmap[domain][group]) as usize;
        let queue = &mut self.queues[domain][priority];
        let thread = queue.head;
        // SAFETY: 位图只标记非空队列，调用方独占链接。
        unsafe {
            queue.unlink(thread, ptr::null_mut());
            let empty = queue.head.is_null();
            self.finish_unlink(thread, domain, priority, empty);
        }
        thread
    }

    /// 将已在就绪队列中的线程移到同优先级队首。
    #[inline]
    pub(super) unsafe fn move_to_front(&mut self, thread: *mut Tcb) {
        // SAFETY: 线程及其所在就绪队列由调用方独占。
        unsafe {
            let domain = usize::from((*thread).domain);
            let priority = usize::from((*thread).priority);
            let queue = &mut self.queues[domain][priority];
            if queue.head != thread {
                queue.unlink(thread, (*thread).ready_links.previous);
                queue.insert_between(ptr::null_mut(), queue.head, thread, thread);
                (*thread).release_at = Tick::ZERO;
            }
        }
    }

    #[inline]
    pub(super) unsafe fn insert(&mut self, head: *mut Tcb, tail: *mut Tcb, front: bool) {
        // SAFETY: 调用者持有整段链，所有节点均已标记排队，段内的双向链接有效。
        unsafe {
            let domain = usize::from((*head).domain);
            let priority = usize::from((*head).priority);
            let queue = &mut self.queues[domain][priority];
            if front {
                queue.insert_between(ptr::null_mut(), queue.head, head, tail);
            } else {
                queue.insert_between(queue.tail, ptr::null_mut(), head, tail);
            }
            self.bitmap[domain][priority / 64] |= 1 << (priority % 64);
            self.groups[domain] |= 1 << (priority / 64);
        }
    }

    #[inline(always)]
    pub(super) unsafe fn unlink(&mut self, thread: *mut Tcb) {
        // SAFETY: 线程已在就绪队列中，双向链接有效且由本核独占。
        unsafe {
            let domain = usize::from((*thread).domain);
            let priority = usize::from((*thread).priority);
            let queue = &mut self.queues[domain][priority];
            queue.unlink(thread, (*thread).ready_links.previous);
            let empty = queue.head.is_null();
            self.finish_unlink(thread, domain, priority, empty);
        }
    }

    #[inline(always)]
    unsafe fn finish_unlink(
        &mut self,
        thread: *mut Tcb,
        domain: usize,
        priority: usize,
        empty: bool,
    ) {
        // SAFETY: 调用方刚从对应队列摘下该线程，仍独占线程和位图。
        unsafe {
            (*thread).queued = false;
            (*thread).release_at = Tick::ZERO;
        }
        if empty {
            let group = priority / 64;
            let bitmap = &mut self.bitmap[domain][group];
            *bitmap &= !(1 << (priority % 64));
            if *bitmap == 0 {
                self.groups[domain] &= !(1 << group);
            }
        }
    }
}

const _: () = {
    assert!(align_of::<ReadyQueues>() >= usize::SZ_32);
    assert!(moa_align::is_aligned(mem::offset_of!(ReadyQueues, bitmap), usize::SZ_32));
    assert!(moa_align::is_aligned(mem::offset_of!(ReadyQueues, queues), usize::SZ_16));
};

#[cfg(test)]
mod tests {
    use core::{array, ptr};

    use moa_time::Tick;

    use crate::kernel::KernelState;
    use crate::object::{Refill, SchedContext, Tcb, ThreadState};

    #[test]
    fn enqueue_front_preserves_active_and_inactive_domain_order() {
        let mut kernel = KernelState::test_storage();
        let mut threads: [Tcb; 5] = array::from_fn(|_| Tcb::new());
        let mut refills = [[Refill::EMPTY; 2]; 5];
        // SAFETY: 所有线程、SC 和补充数组在两个域的队列排空之前保持有效。
        unsafe {
            let mut contexts = refills.each_mut().map(|r| SchedContext::new(r.as_mut_ptr(), 2));
            for (i, thread) in threads.iter_mut().enumerate() {
                contexts[i].refills.configure(
                    Tick::ZERO,
                    Tick::from(10),
                    Tick::ZERO,
                    2,
                    false,
                    false,
                );
                thread.domain = u8::from(i >= 3);
                kernel.bind_sc(ptr::null_mut(), &raw mut contexts[i], thread);
                thread.state = ThreadState::Runnable;
                kernel.enqueue_front(thread);
            }
            // 活动域初始次序为 2、1、0，非活动域为 3、4。
            kernel.enqueue_front(&raw mut threads[1]);
            kernel.enqueue_front(&raw mut threads[1]);
            kernel.enqueue_front(&raw mut threads[4]);
            for (domain, order) in [(0, &[1, 2, 0][..]), (1, &[3, 4][..])] {
                for &i in order {
                    let thread = &raw mut threads[i];
                    assert_eq!(kernel.sched.ready.queues[domain][0].head, thread);
                    assert!(threads[i].ready_links.previous.is_null());
                    kernel.dequeue_ready(thread);
                }
                assert!(kernel.sched.ready.queues[domain][0].tail.is_null());
                assert_eq!(kernel.sched.ready.bitmap[domain][0], 0);
                assert_eq!(kernel.sched.ready.groups[domain], 0);
            }
        }
    }
}
