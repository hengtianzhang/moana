// SPDX-License-Identifier: Apache-2.0
//! 单核心 IPC 对象；等待队列直接链接线程，不分配队列节点。

use core::ptr;

use moa_types::repr_enum;
use moa_uapi::{ErrorCode, IpcBuffer};

use super::queue::{ThreadLinks, WaitQueue};
use super::{Capability, CapabilitySlot, DebugContext, FpContext, InvocationError};
use crate::arch::TrapFrame;

repr_enum! {
    /// 线程的内核执行状态。
    pub(crate) enum ThreadState: u64, start = 0, step = 1 {
        /// 显式停止或没有可恢复的调用关系。
        Inactive,
        /// 可以参与调度，仍须检查 SC 预算。
        Runnable,
        /// 等待发送。
        Sending,
        /// 等待接收。
        Receiving,
        /// 等待通知。
        Waiting,
        /// 等待回复。
        Calling,
    }
}

/// 一份到期补充的预算，单位为硬件 tick。
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Refill {
    /// 最早可以使用的时刻。
    pub(crate) ready: u64,
    /// 可使用的预算。
    pub(crate) amount: u64,
}

/// 通知对象，独立保存待处理状态，零 badge 也可以是有效信号。
#[repr(C)]
#[derive(Debug)]
pub(crate) struct Notification {
    pub(crate) waiters: WaitQueue,
    pub(crate) pending: bool,
    pub(crate) badge: u64,
    pub(crate) bound: *mut Tcb,
    pub(crate) sc: *mut SchedulingContext,
}

impl Notification {
    /// 构造未绑定的空通知。
    pub(crate) const fn new() -> Self {
        Self {
            waiters: WaitQueue::EMPTY,
            pending: false,
            badge: 0,
            bound: ptr::null_mut(),
            sc: ptr::null_mut(),
        }
    }
}

/// MCS 回复对象及双向 SC 调用链。
#[repr(C)]
#[derive(Debug)]
pub(crate) struct Reply {
    pub(crate) thread: *mut Tcb,
    pub(crate) previous: *mut Self,
    pub(crate) next: *mut Self,
    pub(crate) sc: *mut SchedulingContext,
}

impl Reply {
    /// 构造没有调用者的回复对象。
    pub(crate) const fn new() -> Self {
        Self {
            thread: ptr::null_mut(),
            previous: ptr::null_mut(),
            next: ptr::null_mut(),
            sc: ptr::null_mut(),
        }
    }

    /// 把 Reply 压到 SC 调用链顶，只有链顶持有 SC 指针。
    #[inline(always)]
    pub(super) unsafe fn push(reply: *mut Self, sc: *mut SchedulingContext) {
        // SAFETY: 调用方独占 SC 的调用链，reply 尚未入链。
        unsafe {
            let previous = (*sc).reply;
            (*reply).previous = previous;
            (*reply).next = ptr::null_mut();
            (*reply).sc = sc;
            if !previous.is_null() {
                (*previous).next = reply;
                (*previous).sc = ptr::null_mut();
            }
            (*sc).reply = reply;
        }
    }

    /// 摘下链顶。正常回复将 SC 交回上一层，取消捐赠时断开原调用链。
    #[inline(always)]
    pub(super) unsafe fn pop(reply: *mut Self, sc: *mut SchedulingContext, return_sc: bool) {
        // SAFETY: reply 是本核独占的 SC 链顶，前驱若存在则仍然存活。
        unsafe {
            let previous = (*reply).previous;
            (*sc).reply = if return_sc { previous } else { ptr::null_mut() };
            if !previous.is_null() {
                (*previous).next = ptr::null_mut();
                if return_sc {
                    (*previous).sc = sc;
                }
            }
        }
    }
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
    pub(super) unsafe fn handoff(sc: *mut Self, from: *mut Tcb, to: *mut Tcb) {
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

    pub(super) const fn sporadic(&self) -> bool {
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

repr_enum! {
    /// TCB 内部能力槽在连续槽数组中的索引。
    pub(crate) enum TcbSlot: usize, start = 0, step = 1 {
        CSpace,
        VSpace,
        IpcBuffer,
        FaultEndpoint,
        TimeoutEndpoint,
    }
}

/// 线程对象，现场和能力直接留在对象内。
///
/// 快速路径只访问实际需要的字段，不把整个现场复制为请求对象。
/// 原始链接由内核独占维护，对象在删除最后一份能力前必须保持地址稳定。
#[repr(C)]
#[derive(Debug)]
pub(crate) struct Tcb {
    /// 已保存的用户寄存器；PC 是下一条待执行指令。
    pub(crate) frame: TrapFrame,
    pub(crate) state: ThreadState,
    pub(crate) priority: u8,
    pub(crate) mcp: u8,
    pub(crate) domain: u8,
    pub(crate) sc: *mut SchedulingContext,
    pub(crate) notification: *mut Notification,
    pub(crate) reply: *mut Reply,
    /// 当前等待队列。发送线程的指针由 `Endpoint::wait_queue` 从完整端点取得。
    pub(super) wait_queue: *mut WaitQueue,
    pub(super) wait_links: ThreadLinks,
    pub(crate) fault: u64,
    pub(crate) fp: *mut FpContext,
    /// 本次绑定以来已执行 FP/SIMD 指令，切回线程时需要恢复其硬件现场。
    pub(crate) fp_used: bool,
    pub(crate) slots: [CapabilitySlot; TcbSlot::ALL.len()],
    /// 绑定时计算的内核线性地址，使用前须检查 buffer 槽仍持有相应权限。
    pub(crate) buffer_ptr: *mut IpcBuffer,
    pub(super) ready_links: ThreadLinks,
    /// 线程已链接到就绪队列或等待补充的同组线程环。
    pub(crate) queued: bool,
    pub(crate) release_leader: bool,
    pub(super) release_links: ThreadLinks,
    /// 零表示直接就绪。大于本核已释放时刻表示仍在等待补充。
    pub(crate) release_at: u64,
    pub(crate) yield_to: *mut SchedulingContext,
    pub(crate) yield_reply: bool,
    pub(crate) debug: *mut DebugContext,
    pub(crate) fault_address: u64,
    pub(crate) fault_receive: bool,
    pub(crate) fault_pc: u64,
    pub(crate) fault_details: [u64; 3],
    pub(crate) lookup_fault: InvocationError,
    pub(crate) send_badge: u64,
    // 同一 badge 的发送者按端点顺序成环，环首同时是按 badge 位查找的树节点。
    pub(super) badge_links: ThreadLinks,
    pub(super) badge_children: [*mut Self; 2],
    pub(crate) send_rights: u64,
    pub(crate) send_call: bool,
    pub(crate) send_donate: bool,
}

impl Tcb {
    /// 构造停止的线程，不授予能力、预算或地址空间。
    pub(crate) fn new() -> Self {
        Self {
            frame: TrapFrame::default(),
            state: ThreadState::Inactive,
            priority: 0,
            mcp: 0,
            domain: 0,
            sc: ptr::null_mut(),
            notification: ptr::null_mut(),
            reply: ptr::null_mut(),
            wait_queue: ptr::null_mut(),
            wait_links: ThreadLinks::EMPTY,
            fault: 0,
            fp: ptr::null_mut(),
            fp_used: false,
            slots: [const { CapabilitySlot::new(Capability::NULL) }; TcbSlot::ALL.len()],
            buffer_ptr: ptr::null_mut(),
            ready_links: ThreadLinks::EMPTY,
            queued: false,
            release_leader: false,
            release_links: ThreadLinks::EMPTY,
            release_at: 0,
            yield_to: ptr::null_mut(),
            yield_reply: false,
            debug: ptr::null_mut(),
            fault_address: 0,
            fault_receive: false,
            fault_pc: 0,
            fault_details: [0; 3],
            lookup_fault: InvocationError::new(ErrorCode::NoError),
            send_badge: 0,
            badge_links: ThreadLinks::EMPTY,
            badge_children: [ptr::null_mut(); 2],
            send_rights: 0,
            send_call: false,
            send_donate: false,
        }
    }

    #[inline(always)]
    pub(crate) const fn cap(&self, slot: TcbSlot) -> Capability {
        self.slots[slot.value()].cap
    }

    /// 读取本核当前 TCB 的指针，空指针表示尚未选中线程。
    #[inline]
    pub(crate) fn current() -> *mut Self {
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                let tcb: *mut Self;
                // SAFETY: 内核在 EL1 读取本核的线程指针。
                unsafe {
                    core::arch::asm!(
                        "mrs {}, tpidr_el1",
                        out(reg) tcb,
                        options(nomem, nostack, preserves_flags),
                    );
                }
                tcb
            }
            _ => unreachable!(),
        }
    }

    /// 设置本核当前 TCB 的指针，传入空指针可清除当前线程。
    ///
    /// # Safety
    /// 调用时须屏蔽异常。选中的 TCB 须由本核独占并保持地址稳定，
    /// 直到线程再次陷入内核并被换出。返回用户态前须准备好有效的 EL0 现场。
    #[inline]
    pub(crate) unsafe fn set_current(tcb: *mut Self) {
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                // SAFETY: 调用方保证本核独占线程选择及目标 TCB。
                unsafe {
                    core::arch::asm!(
                        "msr tpidr_el1, {}",
                        in(reg) tcb,
                        options(nostack, preserves_flags),
                    );
                }
            }
            _ => {
                let _ = tcb;
                unreachable!()
            }
        }
    }
}

/// 同步会合点，一条按优先级排列的双向等待队列。
#[repr(C)]
#[derive(Debug)]
pub(crate) struct Endpoint {
    pub(crate) waiters: WaitQueue,
    pub(crate) sending: bool,
    pub(super) badges: *mut Tcb,
}

impl Endpoint {
    /// 发送线程从队列指针找回 badge 索引，保留完整端点指针的来源。
    #[inline(always)]
    pub(super) const fn wait_queue(endpoint: *mut Self) -> *mut WaitQueue {
        const { assert!(core::mem::offset_of!(Endpoint, waiters) == 0) };
        endpoint.cast()
    }

    /// 构造空端点。
    pub(crate) const fn new() -> Self {
        Self { waiters: WaitQueue::EMPTY, sending: false, badges: ptr::null_mut() }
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
