// SPDX-License-Identifier: Apache-2.0
//! SC、调度控制和域控制的对象调用。

use core::mem::size_of;
use core::ptr;

use moa_time::{NSEC_PER_SEC, Tick, TimeNs};
use moa_uapi::{
    DomainControlOp, ErrorCode, SchedContextFlags, SchedContextOp, SchedControlOp, Syscall,
};

use super::{
    CapabilityKind, DomainEntry, Invocation, InvocationError, KernelEntry, Notification, Refill,
    SchedulingContext, Tcb, ThreadState,
};
use crate::config::KernelConfig;

impl<C: KernelConfig, const RAM_BASE: u64> KernelEntry<'_, C, RAM_BASE> {
    fn nanos_to_ticks(nanos: TimeNs, round_up: bool) -> Option<u64> {
        let ticks = if round_up {
            Self::TICK_RATE.nanos_to_ticks_ceil(nanos)
        } else {
            Self::TICK_RATE.nanos_to_ticks_floor(nanos)
        }?;
        (ticks.value() <= u64::MAX / 4).then_some(ticks.value())
    }

    pub(crate) unsafe fn invoke_sched(
        &mut self,
        request: &Invocation,
    ) -> Result<(), InvocationError> {
        // SAFETY: 分发已解析并保活目标能力和附带槽，参数按方法逐项检查。
        unsafe {
            match (*request.slot).cap.kind() {
                CapabilityKind::SchedulingControl => self.configure_sc(request),
                CapabilityKind::SchedulingContext => self.invoke_sc(request),
                CapabilityKind::DomainControl => self.invoke_domain_control(request),
                _ => Err(InvocationError::new(ErrorCode::IllegalOperation)),
            }
        }
    }

    unsafe fn configure_sc(&mut self, request: &Invocation) -> Result<(), InvocationError> {
        if request.label != SchedControlOp::Configure.value() {
            return Err(InvocationError::new(ErrorCode::IllegalOperation));
        }
        request.require(5, 1)?;
        // SAFETY: 消息长度和附带能力数已检查。
        unsafe {
            let cap = request.cap(0);
            if cap.kind() != CapabilityKind::SchedulingContext {
                return Err(InvocationError::argument(ErrorCode::InvalidCapability, 0));
            }
            let budget_ns = TimeNs::from(request.word(0));
            let period_ns = TimeNs::from(request.word(1));
            let extra = request.word(2);
            let minimum = TimeNs::from(NSEC_PER_SEC.div_ceil(C::COUNTER_FREQUENCY_HZ));
            let maximum = Self::TICK_RATE
                .ticks_to_nanos_floor(Tick::from(u64::MAX / 4))
                .unwrap_or(TimeNs::from(u64::MAX));
            let budget = Self::nanos_to_ticks(budget_ns, false)
                .filter(|ticks| *ticks != 0)
                .ok_or_else(|| InvocationError::range(minimum.value(), maximum.value()))?;
            if period_ns < budget_ns {
                return Err(InvocationError::range(budget_ns.value(), maximum.value()));
            }
            let period = if period_ns == budget_ns {
                0
            } else {
                Self::nanos_to_ticks(period_ns, true)
                    .ok_or_else(|| InvocationError::range(budget_ns.value(), maximum.value()))?
            };
            let bytes = 1_usize
                .checked_shl(u32::try_from(cap.size_bits()).unwrap_or(u32::MAX))
                .ok_or_else(|| InvocationError::range(0, 0))?;
            let capacity =
                bytes.saturating_sub(size_of::<SchedulingContext>()) / size_of::<Refill>();
            if capacity < 2 || extra > (capacity - 2) as u64 {
                return Err(InvocationError::range(0, capacity.saturating_sub(2) as u64));
            }
            let sc = cap.pointer::<SchedulingContext>();
            let preserve = (*sc).length != 0
                && (!(*sc).owner.is_null()
                    || !(*sc).notification.is_null()
                    || !(*sc).reply.is_null());
            let badge = request.word(3);
            let flags = request.word(4);
            (*sc).configure_refills(
                self.sched.now,
                budget,
                period,
                usize::try_from(extra).unwrap() + 2,
                preserve,
            );
            (*sc).badge = badge;
            (*sc).set_sporadic(flags & SchedContextFlags::SPORADIC.value() != 0);
            self.refresh_sc(sc);
            Ok(())
        }
    }

    unsafe fn invoke_sc(&mut self, request: &Invocation) -> Result<(), InvocationError> {
        let operation = SchedContextOp::try_from(request.label)
            .ok_or_else(|| InvocationError::new(ErrorCode::IllegalOperation))?;
        // SAFETY: 目标种类由外层分发保证，附带能力在使用前检查。
        unsafe {
            let sc = (*request.slot).cap.pointer::<SchedulingContext>();
            match operation {
                SchedContextOp::Bind => {
                    request.require(0, 1)?;
                    let cap = request.cap(0);
                    match cap.kind() {
                        CapabilityKind::Tcb => {
                            let thread = cap.pointer::<Tcb>();
                            self.check_sc_bind(sc, thread, false)?;
                            self.bind_sc(sc, thread);
                        },
                        CapabilityKind::Notification => {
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
                        CapabilityKind::Tcb => {
                            let thread = cap.pointer::<Tcb>();
                            if (*sc).owner != thread || thread == request.thread {
                                return Err(InvocationError::new(ErrorCode::IllegalOperation));
                            }
                            self.unbind_sc_thread(sc);
                        },
                        CapabilityKind::Notification => {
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
                    self.syscall.result[0] = Self::consumed_ns(sc).value();
                    self.syscall.result_len = 1;
                },
                SchedContextOp::YieldTo => self.yield_to(request, sc)?,
            }
            Ok(())
        }
    }

    pub(crate) unsafe fn check_sc_bind(
        &self,
        sc: *mut SchedulingContext,
        thread: *mut Tcb,
        allow_existing: bool,
    ) -> Result<(), InvocationError> {
        // SAFETY: 验证阶段只读两个已解析的对象。
        unsafe {
            if allow_existing && (*thread).sc == sc && (*sc).owner == thread {
                return Ok(());
            }
            if !(*sc).owner.is_null()
                || !(*thread).sc.is_null()
                || ((*thread).state != ThreadState::Runnable
                    && (*thread).state != ThreadState::Inactive
                    && !(*sc).ready(self.sched.now))
            {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
        }
        Ok(())
    }

    pub(crate) unsafe fn bind_sc(&mut self, sc: *mut SchedulingContext, thread: *mut Tcb) {
        // SAFETY: 双方已验证无冲突，不改变显式挂起或 IPC 等待状态。
        unsafe {
            (*sc).owner = thread;
            (*thread).sc = sc;
            if (*sc).sporadic() && thread != self.current {
                (*sc).unblock(self.sched.now);
            }
            self.refresh_sc(sc);
        }
    }

    pub(crate) unsafe fn unbind_sc_thread(&mut self, sc: *mut SchedulingContext) {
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

    unsafe fn yield_to(
        &mut self,
        request: &Invocation,
        sc: *mut SchedulingContext,
    ) -> Result<(), InvocationError> {
        // SAFETY: 调用者与 SC 均保活，SC 与等待线程互相记录延期引用。
        unsafe {
            let target = (*sc).owner;
            let caller = request.thread;
            if target.is_null() || target == caller || (*target).priority > (*caller).mcp {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
            if !(*sc).yield_from.is_null() {
                self.complete_yield((*sc).yield_from);
            }
            self.refresh_sc(sc);
            if (*target).state == ThreadState::Runnable
                && (*sc).ready(self.sched.now)
                && (*target).domain == self.sched.domain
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
                self.syscall.result[0] = Self::consumed_ns(sc).value();
                self.syscall.result_len = 1;
            }
            Ok(())
        }
    }

    unsafe fn invoke_domain_control(
        &mut self,
        request: &Invocation,
    ) -> Result<(), InvocationError> {
        let operation = DomainControlOp::try_from(request.label)
            .ok_or_else(|| InvocationError::new(ErrorCode::IllegalOperation))?;
        let domain_count = u64::from(self.sched.domain_count);
        // SAFETY: 方法参数和对象种类在状态提交前完整验证。
        unsafe {
            match operation {
                DomainControlOp::Set => {
                    request.require(1, 1)?;
                    let domain = request.word(0);
                    let cap = request.cap(0);
                    if domain >= domain_count || cap.kind() != CapabilityKind::Tcb {
                        return Err(InvocationError::argument(ErrorCode::InvalidArgument, 0));
                    }
                    let thread = cap.pointer::<Tcb>();
                    let pending = (*thread).release_at > self.sched.released_through;
                    self.remove_release(thread);
                    self.dequeue_ready(thread);
                    (*thread).domain = u8::try_from(domain).unwrap();
                    if pending || thread != self.current {
                        self.enqueue_ready(thread);
                    }
                },
                DomainControlOp::ScheduleConfigure => {
                    request.require(3, 0)?;
                    let index = request.word(0);
                    let domain = request.word(1);
                    let nanos = TimeNs::from(request.word(2));
                    if index >= (self.domains.entries.len() - 1) as u64 {
                        return Err(InvocationError::range(
                            0,
                            (self.domains.entries.len() - 2) as u64,
                        ));
                    }
                    if domain >= domain_count {
                        return Err(InvocationError::range(0, domain_count - 1));
                    }
                    if nanos.value() == 0
                        && (domain != 0 || usize::try_from(index).unwrap() == self.domains.start)
                    {
                        return Err(InvocationError::argument(ErrorCode::InvalidArgument, 2));
                    }
                    let duration = Self::nanos_to_ticks(nanos, true)
                        .ok_or_else(|| InvocationError::argument(ErrorCode::InvalidArgument, 2))?;
                    self.domains.entries[usize::try_from(index).unwrap()] =
                        DomainEntry { domain: u8::try_from(domain).unwrap(), duration };
                },
                DomainControlOp::ScheduleSetStart => {
                    request.require(1, 0)?;
                    let index = request.word(0);
                    if index >= self.domains.entries.len() as u64 {
                        return Err(InvocationError::range(
                            0,
                            (self.domains.entries.len() - 1) as u64,
                        ));
                    }
                    if self.domains.entries[usize::try_from(index).unwrap()].duration == 0 {
                        return Err(InvocationError::argument(ErrorCode::InvalidArgument, 0));
                    }
                    self.domains.start = usize::try_from(index).unwrap();
                    self.switch_domain(usize::try_from(index).unwrap());
                },
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use core::{array, ptr};

    use moa_time::TimeNs;
    use moa_uapi::{CapRights, DomainControlOp, ErrorCode, Syscall};

    use super::{Invocation, InvocationError, Refill, SchedulingContext, Tcb, ThreadState};
    use crate::config::KernelConfig;
    use crate::kernel::KernelState;
    use crate::syscall::{Capability, CapabilityKind, CapabilitySlot, KernelEntry};

    #[test]
    fn domain_requests_respect_the_local_limit() {
        let mut global = KernelState::test_storage();
        let mut kernel = KernelState::test_entry(&mut global);
        kernel.sched.domain_count = 2;
        let mut caller = Tcb::STOPPED;
        let mut target = Tcb::STOPPED;
        // SAFETY: 能力槽与两个 TCB 在各次调用期间均存活，且由本测试独占。
        unsafe {
            let mut slot = CapabilitySlot::new(Capability::new(
                CapabilityKind::Tcb,
                ptr::from_mut(&mut target) as u64,
                0,
                CapRights::ALL,
                0,
                false,
            ));
            let mut request = Invocation {
                thread: &raw mut caller,
                slot: ptr::null_mut(),
                label: DomainControlOp::Set.value(),
                length: 1,
                extra: [&raw mut slot, ptr::null_mut(), ptr::null_mut()],
                extra_count: 1,
            };
            caller.frame.user.x[2] = 1;
            kernel.invoke_domain_control(&request).unwrap();
            caller.frame.user.x[2] = 2;
            assert_eq!(
                kernel.invoke_domain_control(&request),
                Err(InvocationError::argument(ErrorCode::InvalidArgument, 0))
            );
            assert_eq!(target.domain, 1);

            request.label = DomainControlOp::ScheduleConfigure.value();
            request.length = 3;
            request.extra_count = 0;
            caller.frame.user.x[2..5].copy_from_slice(&[1, 1, 100]);
            kernel.invoke_domain_control(&request).unwrap();
            (*request.thread).frame.user.x[3] = 2;
            assert_eq!(kernel.invoke_domain_control(&request), Err(InvocationError::range(0, 1)));
            assert_eq!(kernel.domains.entries[1].domain, 1);
        }
    }

    #[test]
    fn replacing_a_yield_waiter_leaves_other_contexts_pending() {
        let mut global = KernelState::test_storage();
        let mut kernel = KernelState::test_entry(&mut global);
        let mut threads: [Tcb; 5] = array::from_fn(|_| Tcb::STOPPED);
        let mut refills = [[Refill::EMPTY; 2]; 2];
        // SAFETY: 两个 SC 和全部调用者在延期读取完成前保持地址稳定。
        unsafe {
            let mut contexts =
                refills.each_mut().map(|r| SchedulingContext::new(r.as_mut_ptr(), 2));
            for i in 0..2 {
                contexts[i].configure_refills(0, 10, 0, 2, false);
                threads[i].state = ThreadState::Runnable;
                kernel.bind_sc(&raw mut contexts[i], &raw mut threads[i]);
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
                kernel.yield_to(&request, &raw mut contexts[target]).unwrap();
            }
            assert_eq!(threads[2].frame.user.x[2], 7);
            assert!(threads[2].yield_to.is_null());
            assert_eq!(kernel.sched.pending_yields, 2);
            kernel.cancel_yield(&raw mut threads[3]);
            kernel.forget_sc(&raw mut contexts[0]);
            assert_eq!(kernel.sched.pending_yields, 0);
            assert!(contexts.iter().all(|sc| sc.yield_from.is_null()));
        }
    }

    #[test]
    fn sched_durations_round_to_ticks_and_respect_the_refill_limit() {
        fn nanos_to_ticks<C: KernelConfig>(
            _kernel: &KernelEntry<'_, C, 0>,
            nanos: TimeNs,
            round_up: bool,
        ) -> Option<u64> {
            KernelEntry::<C, 0>::nanos_to_ticks(nanos, round_up)
        }

        let mut global = KernelState::test_storage();
        {
            let kernel = KernelState::test_entry_at::<62_500_000>(&mut global);
            let narrow = u64::MAX / 62_500_000;
            for nanos in [0, 1, 16, 17, narrow, narrow + 1, u64::MAX] {
                assert_eq!(nanos_to_ticks(&kernel, TimeNs::from(nanos), false), Some(nanos / 16));
                assert_eq!(
                    nanos_to_ticks(&kernel, TimeNs::from(nanos), true),
                    Some(nanos.div_ceil(16))
                );
            }
        }
        let kernel = KernelState::test_entry(&mut global);
        assert_eq!(nanos_to_ticks(&kernel, TimeNs::from(u64::MAX / 4), true), Some(u64::MAX / 4));
        assert_eq!(nanos_to_ticks(&kernel, TimeNs::from(u64::MAX / 4 + 1), false), None);
    }
}
