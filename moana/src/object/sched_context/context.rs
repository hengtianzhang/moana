// SPDX-License-Identifier: Apache-2.0
//! Scheduling context and refill storage.

use core::ptr;

use moa_time::Tick;
use moa_uapi::{CapRights, ErrorCode, PhysAddr, SchedContextOp, Syscall};

use super::refill::{Refill, RefillQueue};
use crate::config::KernelConfig;
use crate::kernel::{Cap, CapabilityKind, KernelState};
use crate::object::{Notification, NotificationCap, Reply, Tcb, ThreadState};
use crate::syscall::{Invocation, InvocationError, Result};

/// Single-core MCS scheduling context.
///
/// The refill array resides in the SC object's own storage. The syscall does
/// not allocate heap memory.
#[repr(C)]
#[derive(Debug)]
pub(crate) struct SchedContext {
    /// The thread holding the budget may change via IPC transfer.
    pub(crate) owner: *mut Tcb,
    /// Can pass this SC to the notification object of the awakened thread.
    pub(crate) notification: *mut Notification,
    /// Top of the IPC budget borrowing chain.
    pub(crate) reply: *mut Reply,
    /// Current budget and refill schedule.
    pub(crate) refills: RefillQueue,
    /// The actual execution time settled to the user, measured in ticks.
    pub(crate) consumed: Tick,
    /// User identifier associated with timeout fault reporting.
    pub(crate) badge: u64,
    /// Wait for the thread scheduled by this `YieldTo`.
    pub(crate) yield_from: *mut Tcb,
}

impl SchedContext {
    pub(crate) const MIN_REFILLS: u64 = 2;

    /// Construct an unconfigured SC over the caller's refill array.
    ///
    /// # Safety
    ///
    /// The array contains at least two valid entries and maintains exclusive, address-stable access
    /// throughout the entire duration of SC usage.
    /// SC and arrays can be accessed by only one real-time kernel instance.
    pub(crate) const unsafe fn new(refills: *mut Refill, capacity: usize) -> Self {
        Self {
            owner: ptr::null_mut(),
            notification: ptr::null_mut(),
            reply: ptr::null_mut(),
            refills: RefillQueue::new(refills, capacity),
            consumed: Tick::ZERO,
            badge: 0,
            yield_from: ptr::null_mut(),
        }
    }

    /// Initialize a zeroed SC and its trailing refill array.
    ///
    /// # Safety
    ///
    /// `context` must point to aligned, zeroed, exclusively held storage with room for `capacity`
    /// trailing refill entries.
    pub(crate) const unsafe fn init_zeroed(context: *mut Self, capacity: usize) {
        // SAFETY: Retype zeroed the header and tail. The refill ring only needs the
        // array address and capacity.
        unsafe {
            let entries = context.add(1).cast::<Refill>();
            RefillQueue::init_zeroed(&raw mut (*context).refills, entries, capacity);
        }
    }

    /// Bind the SC thread to the receiver. When no thread is bound, the original owner is null.
    #[inline(always)]
    pub(crate) unsafe fn handoff(sc: *mut Self, from: *mut Tcb, to: *mut Tcb) {
        // SAFETY: The caller has already handled the original thread's queuing state, and the
        // receiver still does not hold SC.
        unsafe {
            if !from.is_null() {
                (*from).sc = ptr::null_mut();
            }
            (*sc).owner = to;
            (*to).sc = sc;
        }
    }

    /// Accumulate actual execution time and debit the refill ring for this interval.
    ///
    /// # Safety
    ///
    /// `usage` must be positive. The caller must have exclusive access to a
    /// valid SC and refill array.
    #[inline(always)]
    pub(crate) unsafe fn charge(&mut self, usage: Tick) -> bool {
        if !self.refills.is_configured() {
            return false;
        }
        self.consumed += usage;
        // SAFETY: The refill ring is configured. The caller guarantees nonzero usage and exclusive
        // access to valid storage.
        unsafe { self.refills.charge(usage) }
    }
}

pub(crate) type SchedContextCap = Cap<{ CapabilityKind::SchedContext }>;

impl SchedContextCap {
    /// # Safety
    ///
    /// The address must refer to a live SC. `capacity` must equal the number of refill entries that
    /// fit in the backing storage.
    pub(crate) const unsafe fn new_sched_context(physical: PhysAddr, capacity: u64) -> Self {
        // SAFETY: The caller guarantees that the object and capacity are valid.
        unsafe { Self::new(CapRights::ALL, 0, physical, capacity) }
    }

    #[inline(always)]
    pub(crate) const fn context<C: KernelConfig>(&self) -> *mut SchedContext {
        self.as_raw().pointer::<C, _>()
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
        // SAFETY: Target types are guaranteed by outer distribution, with capability checks
        // performed prior to usage.
        unsafe {
            let sc = SchedContextCap::unchecked_from(&(*request.slot).cap).context::<C>();
            match operation {
                SchedContextOp::Bind => {
                    request.require(0, 1)?;
                    let cap = request.cap(0);
                    match cap.kind() {
                        Some(CapabilityKind::Tcb) => {
                            let thread = cap.pointer::<C, Tcb>();
                            self.check_sc_bind(sc, thread)?;
                            self.bind_sc(request.thread, sc, thread);
                        },
                        Some(CapabilityKind::Notification) => {
                            let notification =
                                NotificationCap::unchecked_from(cap).notification::<C>();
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
                            let thread = cap.pointer::<C, Tcb>();
                            if (*sc).owner != thread || thread == request.thread {
                                return Err(InvocationError::new(ErrorCode::IllegalOperation));
                            }
                            self.unbind_sc_thread(sc);
                        },
                        Some(CapabilityKind::Notification) => {
                            let notification =
                                NotificationCap::unchecked_from(cap).notification::<C>();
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
                    self.syscall.set_word_reply(Self::consumed_ns::<C>(sc).value());
                },
                SchedContextOp::YieldTo => self.yield_to::<C>(request, sc)?,
            }
            Ok(())
        }
    }

    unsafe fn check_sc_bind(&self, sc: *mut SchedContext, thread: *mut Tcb) -> Result<()> {
        // SAFETY: Validation only reads the two resolved objects.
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
        // SAFETY: Both the caller and SC are live. The SC and waiting thread hold reciprocal
        // deferred references.
        unsafe {
            let target = (*sc).owner;
            let caller = request.thread;
            if target.is_null() || target == caller || (*target).priority > (*caller).mcp {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
            if !(*sc).yield_from.is_null() {
                Self::complete_yield::<C>((*sc).yield_from);
            }
            self.refresh_sc(request.thread, sc);
            if (*target).state == ThreadState::Runnable
                && (*sc).refills.ready(self.sched.accounted_at)
                && (*target).domain == self.sched.domains.current
                && (*target).priority >= (*caller).priority
            {
                (*caller).yield_to = sc;
                (*caller).yield_reply = (*caller).frame.user.x[8] == Syscall::Call.value();
                (*sc).yield_from = caller;
                self.dequeue_ready(target);
                self.enqueue_front(target);
                self.sched.reschedule = true;
            } else {
                self.syscall.set_word_reply(Self::consumed_ns::<C>(sc).value());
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
        // SAFETY: Two SCs and all callers maintain address stability until the
        // deferred read completion.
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
                let request =
                    Invocation::decode::<TestBoard>(&raw mut threads[caller], ptr::null_mut())
                        .unwrap();
                contexts[target].consumed = Tick::from(7);
                kernel.yield_to::<TestBoard>(&request, &raw mut contexts[target]).unwrap();
            }
            assert_eq!(threads[2].frame.user.x[2], 7);
            assert!(threads[2].yield_to.is_null());
            assert_eq!(threads[3].yield_to, &raw mut contexts[1]);
            assert_eq!(threads[4].yield_to, &raw mut contexts[0]);
            KernelState::cancel_yield(&raw mut threads[3]);
            kernel.forget_sc::<TestBoard>(&raw mut contexts[0]);
            assert!(threads[3].yield_to.is_null());
            assert!(threads[4].yield_to.is_null());
            assert!(contexts.iter().all(|sc| sc.yield_from.is_null()));
        }
    }
}
