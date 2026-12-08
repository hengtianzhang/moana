// SPDX-License-Identifier: Apache-2.0
//! 调度上下文和补充存储。

use core::ptr;

use moa_uapi::{ErrorCode, SchedContextOp, Syscall};

use crate::config::KernelConfig;
use crate::kernel::{CapabilityKind, KernelState};
use crate::object::{Notification, Reply, Tcb, ThreadState};
use crate::syscall::{Invocation, InvocationError};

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
pub(crate) struct SchedContext {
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

impl SchedContext {
    pub(crate) const MIN_REFILLS: u64 = 2;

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

    pub(crate) const fn set_sporadic(&mut self, sporadic: bool) {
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

impl KernelState {
    pub(crate) unsafe fn invoke_sched_context<C: KernelConfig>(
        &mut self,
        request: &Invocation,
    ) -> Result<(), InvocationError> {
        let operation = SchedContextOp::try_from(request.label)
            .ok_or_else(|| InvocationError::new(ErrorCode::IllegalOperation))?;
        // SAFETY: 目标种类由外层分发保证，附带能力在使用前检查。
        unsafe {
            let sc = (*request.slot).cap.pointer::<SchedContext>();
            match operation {
                SchedContextOp::Bind => {
                    request.require(0, 1)?;
                    let cap = request.cap(0);
                    match cap.kind() {
                        Some(CapabilityKind::Tcb) => {
                            let thread = cap.pointer::<Tcb>();
                            self.check_sc_bind(sc, thread)?;
                            self.bind_sc(request.thread, sc, thread);
                        },
                        Some(CapabilityKind::Notification) => {
                            let notification = cap.pointer::<Notification>();
                            if !(*sc).notification.is_null() || !(*notification).sc.is_null() {
                                return Err(InvocationError::new(ErrorCode::IllegalOperation));
                            }
                            (*sc).notification = notification;
                            (*notification).sc = sc;
                        },
                        _ => {
                            return Err(InvocationError::argument(ErrorCode::InvalidCapability, 0));
                        },
                    }
                },
                SchedContextOp::Unbind => {
                    if (*sc).owner == request.thread {
                        return Err(InvocationError::new(ErrorCode::IllegalOperation));
                    }
                    self.unbind_sc_thread(sc);
                    if !(*sc).notification.is_null() {
                        (*(*sc).notification).sc = ptr::null_mut();
                        (*sc).notification = ptr::null_mut();
                    }
                    if !(*sc).reply.is_null() {
                        (*(*sc).reply).sc = ptr::null_mut();
                        (*sc).reply = ptr::null_mut();
                    }
                },
                SchedContextOp::UnbindObject => {
                    request.require(0, 1)?;
                    let cap = request.cap(0);
                    match cap.kind() {
                        Some(CapabilityKind::Tcb) => {
                            let thread = cap.pointer::<Tcb>();
                            if (*sc).owner != thread || thread == request.thread {
                                return Err(InvocationError::new(ErrorCode::IllegalOperation));
                            }
                            self.unbind_sc_thread(sc);
                        },
                        Some(CapabilityKind::Notification) => {
                            let notification = cap.pointer::<Notification>();
                            if (*sc).notification != notification {
                                return Err(InvocationError::new(ErrorCode::IllegalOperation));
                            }
                            (*notification).sc = ptr::null_mut();
                            (*sc).notification = ptr::null_mut();
                        },
                        _ => {
                            return Err(InvocationError::argument(ErrorCode::InvalidCapability, 0));
                        },
                    }
                },
                SchedContextOp::Consumed => {
                    self.syscall.result[0] = Self::consumed_ns::<C>(sc).value();
                    self.syscall.result_len = 1;
                },
                SchedContextOp::YieldTo => self.yield_to::<C>(request, sc)?,
            }
            Ok(())
        }
    }

    unsafe fn check_sc_bind(
        &self,
        sc: *mut SchedContext,
        thread: *mut Tcb,
    ) -> Result<(), InvocationError> {
        // SAFETY: 验证阶段只读两个已解析的对象。
        unsafe {
            if !(*sc).owner.is_null()
                || !(*thread).sc.is_null()
                || ((*thread).state != ThreadState::Runnable
                    && (*thread).state != ThreadState::Inactive
                    && !(*sc).ready(self.sched.accounted_at))
            {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
        }
        Ok(())
    }

    unsafe fn yield_to<C: KernelConfig>(
        &mut self,
        request: &Invocation,
        sc: *mut SchedContext,
    ) -> Result<(), InvocationError> {
        // SAFETY: 调用者与 SC 均保活，SC 与等待线程互相记录延期引用。
        unsafe {
            let target = (*sc).owner;
            let caller = request.thread;
            if target.is_null() || target == caller || (*target).priority > (*caller).mcp {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
            if !(*sc).yield_from.is_null() {
                self.complete_yield::<C>((*sc).yield_from);
            }
            self.refresh_sc(request.thread, sc);
            if (*target).state == ThreadState::Runnable
                && (*sc).ready(self.sched.accounted_at)
                && (*target).domain == self.sched.domains.current
                && (*target).priority >= (*caller).priority
            {
                (*caller).yield_to = sc;
                (*caller).yield_reply =
                    Syscall::try_from((*caller).frame.user.x[8]) == Some(Syscall::Call);
                (*sc).yield_from = caller;
                self.sched.pending_yields += 1;
                self.dequeue_ready(target);
                self.enqueue_front(target);
                self.sched.reschedule = true;
            } else {
                self.syscall.result[0] = Self::consumed_ns::<C>(sc).value();
                self.syscall.result_len = 1;
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use core::array;
    use core::mem::size_of;

    use moa_sizes::Sizes;
    use moa_uapi::Syscall;

    use super::{Invocation, KernelState, Refill, SchedContext, Tcb, ThreadState, ptr};

    mod config {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/board.rs"));
    }

    use config::TestBoard;

    impl Refill {
        /// 空补充项。
        pub(crate) const EMPTY: Self = Self { ready: 0, amount: 0 };
    }

    #[test]
    fn minimum_sc_keeps_two_refills_and_preserves_the_sporadic_flag() {
        assert!(size_of::<SchedContext>() + 2 * size_of::<Refill>() <= usize::SZ_128);
        let mut storage = [Refill::EMPTY; 2];
        // SAFETY: 两个补充项在此 SC 的使用期间保持独占且地址稳定。
        let mut sc = unsafe { SchedContext::new(storage.as_mut_ptr(), storage.len()) };
        sc.set_sporadic(true);
        sc.set_capacity(storage.len());
        assert!(sc.sporadic());
        sc.set_sporadic(false);
        assert_eq!(sc.capacity(), 2);
    }

    #[test]
    fn replacing_a_yield_waiter_leaves_other_contexts_pending() {
        let mut kernel = KernelState::test_storage();
        let mut threads: [Tcb; 5] = array::from_fn(|_| Tcb::STOPPED);
        let mut refills = [[Refill::EMPTY; 2]; 2];
        // SAFETY: 两个 SC 和全部调用者在延期读取完成前保持地址稳定。
        unsafe {
            let mut contexts = refills.each_mut().map(|r| SchedContext::new(r.as_mut_ptr(), 2));
            for i in 0..2 {
                contexts[i].configure_refills(0, 10, 0, 2, false);
                threads[i].state = ThreadState::Runnable;
                kernel.bind_sc(ptr::null_mut(), &raw mut contexts[i], &raw mut threads[i]);
            }
            for (caller, target) in [(2, 0), (3, 1), (4, 0)] {
                threads[caller].frame.user.x[8] = Syscall::Call.value();
                let request = Invocation {
                    thread: &raw mut threads[caller],
                    slot: ptr::null_mut(),
                    label: 0,
                    length: 0,
                    extra: [ptr::null_mut(); 3],
                    extra_count: 0,
                };
                contexts[target].consumed = 7;
                kernel.yield_to::<TestBoard>(&request, &raw mut contexts[target]).unwrap();
            }
            assert_eq!(threads[2].frame.user.x[2], 7);
            assert!(threads[2].yield_to.is_null());
            assert_eq!(kernel.sched.pending_yields, 2);
            kernel.cancel_yield(&raw mut threads[3]);
            kernel.forget_sc::<TestBoard>(&raw mut contexts[0]);
            assert_eq!(kernel.sched.pending_yields, 0);
            assert!(contexts.iter().all(|sc| sc.yield_from.is_null()));
        }
    }
}
