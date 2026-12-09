// SPDX-License-Identifier: Apache-2.0
//! 调度上下文和补充存储。

use core::ptr;

use moa_time::Tick;
use moa_uapi::{CapRights, ErrorCode, PhysAddr, SchedContextOp, Syscall};

use super::refill::{Refill, RefillQueue};
use crate::config::KernelConfig;
use crate::kernel::{Cap, CapabilityKind, KernelState};
use crate::object::{Notification, NotificationCap, Reply, Tcb, ThreadState};
use crate::syscall::{Invocation, InvocationError, Result};

/// 单核心 MCS 调度上下文。
///
/// 补充数组来自 SC 对象自己的存储，不在 syscall 中申请堆内存。
#[repr(C)]
#[derive(Debug)]
pub(crate) struct SchedContext {
    /// 当前持有预算的线程，可随 IPC 交接改变。
    pub(crate) owner: *mut Tcb,
    /// 可把此 SC 借给被唤醒线程的通知对象。
    pub(crate) notification: *mut Notification,
    /// IPC 预算借用链的链顶。
    pub(crate) reply: *mut Reply,
    /// 当前预算及补充计划。
    pub(crate) refills: RefillQueue,
    /// 尚未结算给用户的实际执行时间，单位为 tick。
    pub(crate) consumed: Tick,
    /// 随超时故障上报的用户标识。
    pub(crate) badge: u64,
    /// 等待本次 `YieldTo` 结算的线程。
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
            // SAFETY: 调用方按 SC 的存续期提供独占的补充数组。
            refills: unsafe { RefillQueue::new(refills, capacity) },
            consumed: Tick::ZERO,
            badge: 0,
            yield_from: ptr::null_mut(),
        }
    }

    /// 初始化已清零的 SC 及其尾部补充数组。
    ///
    /// # Safety
    /// `context` 须指向已对齐、清零且独占的存储，尾部须容纳 `capacity` 个补充项。
    pub(crate) const unsafe fn init_zeroed(context: *mut Self, capacity: usize) {
        // SAFETY: Retype 已清零头部和尾部，补充环只需写入数组地址与容量。
        unsafe {
            let entries = context.add(1).cast::<Refill>();
            RefillQueue::init_zeroed(&raw mut (*context).refills, entries, capacity);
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

    /// 累计实际运行时间，并从补充环扣除本次用量。
    ///
    /// # Safety
    /// `usage` 须大于零。调用方须保证 SC 和补充数组有效且独占。
    #[inline(always)]
    pub(crate) unsafe fn charge(&mut self, usage: Tick) -> bool {
        if !self.refills.is_configured() {
            return false;
        }
        self.consumed += usage;
        // SAFETY: 补充环已配置，调用方保证用量非零和存储有效且独占。
        unsafe { self.refills.charge(usage) }
    }
}

pub(crate) type SchedContextCap = Cap<{ CapabilityKind::SchedContext }>;

impl SchedContextCap {
    /// # Safety
    /// 地址须指向存活的 SC，capacity 须等于其补充环容量。
    pub(crate) const unsafe fn new_sched_context(physical: PhysAddr, capacity: u64) -> Self {
        // SAFETY: 调用方保证对象和容量有效。
        unsafe { Self::new(CapRights::ALL, 0, physical, capacity) }
    }

    #[inline(always)]
    pub(crate) const fn context(&self) -> *mut SchedContext {
        self.as_raw().pointer()
    }

    #[inline(always)]
    pub(crate) const fn capacity(&self) -> u64 {
        self.as_raw().data()
    }
}

impl KernelState {
    pub(crate) unsafe fn invoke_sched_context<C: KernelConfig>(
        &mut self,
        request: &Invocation,
    ) -> Result<()> {
        let operation = SchedContextOp::try_from(request.label)
            .ok_or_else(|| InvocationError::new(ErrorCode::IllegalOperation))?;
        // SAFETY: 目标种类由外层分发保证，附带能力在使用前检查。
        unsafe {
            let sc = SchedContextCap::unchecked_from(&(*request.slot).cap).context();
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
                            let notification = NotificationCap::unchecked_from(cap).notification();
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
                    Reply::clear_sc(sc);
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
                            let notification = NotificationCap::unchecked_from(cap).notification();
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

    unsafe fn check_sc_bind(&self, sc: *mut SchedContext, thread: *mut Tcb) -> Result<()> {
        // SAFETY: 验证阶段只读两个已解析的对象。
        unsafe {
            if !(*sc).owner.is_null()
                || !(*thread).sc.is_null()
                || ((*thread).state != ThreadState::Runnable
                    && (*thread).state != ThreadState::Inactive
                    && !(*sc).refills.ready(self.sched.accounted_at))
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
    ) -> Result<()> {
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
                && (*sc).refills.ready(self.sched.accounted_at)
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

    use moa_time::Tick;
    use moa_uapi::Syscall;

    use super::{Invocation, KernelState, Refill, SchedContext, Tcb, ThreadState, ptr};

    mod config {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/board.rs"));
    }

    use config::TestBoard;

    #[test]
    fn replacing_a_yield_waiter_leaves_other_contexts_pending() {
        let mut kernel = KernelState::test_storage();
        let mut threads: [Tcb; 5] = array::from_fn(|_| Tcb::new());
        let mut refills = [[Refill::EMPTY; 2]; 2];
        // SAFETY: 两个 SC 和全部调用者在延期读取完成前保持地址稳定。
        unsafe {
            let mut contexts = refills.each_mut().map(|r| SchedContext::new(r.as_mut_ptr(), 2));
            for i in 0..2 {
                contexts[i].refills.configure(
                    Tick::ZERO,
                    Tick::from(10),
                    Tick::ZERO,
                    2,
                    false,
                    false,
                );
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
                contexts[target].consumed = Tick::from(7);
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
