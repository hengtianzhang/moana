// SPDX-License-Identifier: Apache-2.0
//! 一次内核入口的线程选择与就绪队列操作。

use core::marker::PhantomData;
use core::ops::{Deref, DerefMut};
use core::ptr;

use moa_align::floor_log2;
use moa_sync::{FakeLock, FakeLockGuard};

use super::{Tcb, ThreadState};
use crate::config::KernelConfig;
use crate::kernel::{KERNEL, KernelState};
use crate::mmap::RAM_VIRT_BASE;

/// 本次入口独占本核状态。调度器的选择在返回时发布到 `TPIDR_EL1`。
pub(crate) struct KernelEntry<'a, C, const RAM_BASE: u64 = RAM_VIRT_BASE> {
    global: FakeLockGuard<'a, KernelState>,
    pub(super) current: *mut Tcb,
    config: PhantomData<C>,
}

impl<C: KernelConfig, const RAM_BASE: u64> KernelEntry<'_, C, RAM_BASE> {
    /// # Safety
    /// 本核已屏蔽异常，且没有其他对全局状态的借用。
    #[inline]
    pub(crate) unsafe fn new() -> Self {
        // SAFETY: 入口独占本核状态，直到交还给异常返回路径。
        Self { global: unsafe { KERNEL.fake_lock() }, current: Tcb::current(), config: PhantomData }
    }

    /// 结束本次入口的独占访问，使返回路径可以借用本核状态。
    #[inline]
    pub(crate) const fn unlock(self) {
        FakeLock::fake_unlock(self.global);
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

    /// 选择最高优先级的有预算线程，返回空指针表示本核应进入 idle。
    ///
    /// # Safety
    ///
    /// 当前线程及所有就绪队列、SC 链接必须有效且由本核独占。
    /// 调用前应完成时间记账并处理已经到期的补充。
    pub(crate) unsafe fn schedule(&mut self) -> *mut Tcb {
        // SAFETY: 调用方保证当前线程和就绪队列有效，队列更新均在本核执行。
        unsafe {
            if !self.current.is_null() {
                let thread = self.current;
                let sc = (*thread).sc;
                if !self.sched.reschedule
                    && (*thread).state == ThreadState::Runnable
                    && (*thread).domain == self.sched.domain
                    && !sc.is_null()
                    && (*sc).ready(self.sched.now)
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
            self.current = ptr::null_mut();
            let domain = usize::from(self.sched.domain);
            if self.sched.ready_groups[domain] != 0 {
                let group = floor_log2(self.sched.ready_groups[domain]) as usize;
                let priority = group * 64 + floor_log2(self.ready.bitmap[domain][group]) as usize;
                let thread = self.ready.queues[domain][priority].head;
                self.dequeue_ready(thread);
                self.current = thread;
            }
        }
        self.current
    }

    /// 获取当前选定线程；只返回地址，不创建对其现场的引用。
    pub(crate) const fn current(&self) -> *mut Tcb {
        self.current
    }

    /// 当前域所有就绪线程的优先级是否不高于指定值。
    #[inline(always)]
    pub(crate) fn highest_priority(&self, priority: u8) -> bool {
        let domain = usize::from(self.sched.domain);
        let group = usize::from(priority) / 64;
        let groups = self.sched.ready_groups[domain];
        if groups == 0 {
            return true;
        }
        if groups >> (group + 1) != 0 {
            return false;
        }
        let above = u64::MAX.checked_shl(u32::from(priority % 64) + 1).unwrap_or(0);
        self.ready.bitmap[domain][group] & above == 0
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
                if (*thread).release_at <= self.sched.released_through {
                    if FRONT && (*thread).domain == self.sched.domain {
                        let domain = usize::from((*thread).domain);
                        let priority = usize::from((*thread).priority);
                        let queue = &mut self.ready.queues[domain][priority];
                        if queue.head != thread {
                            queue.unlink(thread, (*thread).ready_links.previous);
                            queue.insert_between(ptr::null_mut(), queue.head, thread, thread);
                            (*thread).release_at = 0;
                        }
                    }
                    return;
                }
                if (*thread).release_at > self.sched.now {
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
            if sc.is_null() || (*sc).length == 0 {
                return;
            }
            if !(*sc).ready(self.sched.now) {
                self.refresh_sc(sc);
                return;
            }
            (*thread).queued = true;
            self.insert_ready::<FRONT>(thread, thread);
        }
    }

    /// 把同域同优先级的一段 FIFO 链一次接到就绪队列尾部。
    #[inline]
    pub(super) unsafe fn append_ready(&mut self, head: *mut Tcb, tail: *mut Tcb) {
        unsafe { self.insert_ready::<false>(head, tail) }
    }

    #[inline]
    unsafe fn insert_ready<const FRONT: bool>(&mut self, head: *mut Tcb, tail: *mut Tcb) {
        // SAFETY: 调用者持有整段链，所有节点均已标记排队，段内的双向链接有效。
        unsafe {
            let domain = usize::from((*head).domain);
            let priority = usize::from((*head).priority);
            let front = FRONT && (*head).domain == self.sched.domain;
            let queue = &mut self.ready.queues[domain][priority];
            if front {
                queue.insert_between(ptr::null_mut(), queue.head, head, tail);
            } else {
                queue.insert_between(queue.tail, ptr::null_mut(), head, tail);
            }
            self.ready.bitmap[domain][priority / 64] |= 1 << (priority % 64);
            self.sched.ready_groups[domain] |= 1 << (priority / 64);
        }
    }

    /// 常数时间移除已排队线程。
    pub(crate) unsafe fn dequeue_ready(&mut self, thread: *mut Tcb) {
        // SAFETY: 调用方保持队列不变量，thread 及双向链接均由本实例独占。
        unsafe {
            if !(*thread).queued || (*thread).release_at > self.sched.released_through {
                return;
            }
            let domain = usize::from((*thread).domain);
            let priority = usize::from((*thread).priority);
            let queue = &mut self.ready.queues[domain][priority];
            queue.unlink(thread, (*thread).ready_links.previous);
            (*thread).queued = false;
            (*thread).release_at = 0;
            if queue.head.is_null() {
                self.ready.bitmap[domain][priority / 64] &= !(1 << (priority % 64));
                if self.ready.bitmap[domain][priority / 64] == 0 {
                    self.sched.ready_groups[domain] &= !(1 << (priority / 64));
                }
            }
        }
    }
}

impl<C, const RAM_BASE: u64> Deref for KernelEntry<'_, C, RAM_BASE> {
    type Target = KernelState;

    fn deref(&self) -> &Self::Target {
        &self.global
    }
}

impl<C, const RAM_BASE: u64> DerefMut for KernelEntry<'_, C, RAM_BASE> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.global
    }
}

#[cfg(test)]
mod tests {
    use core::marker::PhantomData;
    use core::{array, ptr};

    use moa_boot::{BootConfig, PsciConduit};
    use moa_cpucap::CpuCap;
    use moa_sync::FakeLock;
    use moa_uapi::PhysAddr;

    use super::KernelEntry;
    use crate::config::{IrqchipConfig, KernelConfig};
    use crate::kernel::KernelState;
    use crate::syscall::{Refill, SchedulingContext, Tcb, ThreadState};

    pub(crate) struct TestBoard<const HZ: u64>;

    impl<const HZ: u64> BootConfig for TestBoard<HZ> {
        const PA_BITS: u8 = 48;
        const VA_BITS: u8 = 48;
        const COUNTER_FREQUENCY_HZ: u64 = HZ;
        const PSCI_CONDUIT: PsciConduit = PsciConduit::Hvc;
        const DMA_CACHE_ALIGNMENT: usize = 0;
        const ASID_BITS: u8 = 8;
        const ICACHE_LINE_BYTES: u32 = 64;
        const DCACHE_LINE_BYTES: u32 = 64;
        const ICACHE_PIPT: bool = false;
        const ICACHE_MAINTENANCE_STEP_BYTES: u32 = 64;
        const DCACHE_MAINTENANCE_STEP_BYTES: u32 = 64;
        const CPU_CAP: CpuCap = CpuCap::NONE;
    }

    impl<const HZ: u64> KernelConfig for TestBoard<HZ> {
        const TIMER_INTID: u16 = 27;
        const IRQCHIP: IrqchipConfig = IrqchipConfig::GicV2 {
            irq_count: 1020,
            distributor: PhysAddr::from(0),
            cpu_interface: PhysAddr::from(0),
        };
    }

    impl KernelState {
        pub(crate) fn test_entry(
            storage: &mut FakeLock<Self>,
        ) -> KernelEntry<'_, TestBoard<1_000_000_000>, 0> {
            Self::test_entry_at(storage)
        }

        // 宿主测试页表直接使用进程内地址，因此物理地址无需换算。
        pub(crate) fn test_entry_at<const HZ: u64>(
            storage: &mut FakeLock<Self>,
        ) -> KernelEntry<'_, TestBoard<HZ>, 0> {
            // SAFETY: 测试独占自己的实例，guard 的生命周期受此借用约束。
            KernelEntry {
                global: unsafe { storage.fake_lock() },
                current: ptr::null_mut(),
                config: PhantomData,
            }
        }
    }

    impl<C: KernelConfig> KernelEntry<'_, C, 0> {
        /// 设置本次入口的当前线程与已结算时间。
        ///
        /// # Safety
        ///
        /// 线程、可达能力、队列和 SC 必须地址稳定且由本实例独占。
        /// 异常入口须已保存完整用户现场，当前线程拥有有效 SC，预算定时器已经设置。
        /// now 为最近一次记账时刻；同一 SC 的快速移交不要求重新读取计时器或结算预算。
        /// 当前线程不在就绪队列中，不允许从其他核心进入本实例。
        pub(crate) unsafe fn set_current(&mut self, thread: *mut Tcb, now: u64) {
            self.current = thread;
            self.sched.now = now;
        }
    }

    #[test]
    fn enqueue_front_preserves_active_and_inactive_domain_order() {
        let mut global = KernelState::test_storage();
        let mut kernel = KernelState::test_entry(&mut global);
        let mut threads: [Tcb; 5] = array::from_fn(|_| Tcb::STOPPED);
        let mut refills = [[Refill::EMPTY; 2]; 5];
        // SAFETY: 所有线程、SC 和补充数组在两个域的队列排空之前保持有效。
        unsafe {
            let mut contexts =
                refills.each_mut().map(|r| SchedulingContext::new(r.as_mut_ptr(), 2));
            for (i, thread) in threads.iter_mut().enumerate() {
                contexts[i].configure_refills(0, 10, 0, 2, false);
                thread.domain = u8::from(i >= 3);
                kernel.bind_sc(&raw mut contexts[i], thread);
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
                    assert_eq!(kernel.ready.queues[domain][0].head, thread);
                    assert!(threads[i].ready_links.previous.is_null());
                    kernel.dequeue_ready(thread);
                }
                assert!(kernel.ready.queues[domain][0].tail.is_null());
                assert_eq!(kernel.ready.bitmap[domain][0], 0);
                assert_eq!(kernel.sched.ready_groups[domain], 0);
            }
        }
    }
}
