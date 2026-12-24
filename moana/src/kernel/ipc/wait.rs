// SPDX-License-Identifier: Apache-2.0
//! Manage priority-ordered IPC wait queues and cancel waits.

use core::ptr;

use crate::config::KernelConfig;
use crate::kernel::{KernelState, WaitQueue};
use crate::object::{Endpoint, Tcb, ThreadState};
use crate::syscall::Result;

impl KernelState {
    /// Cancel waits in batches. While paused, nodes can still be removed from the remaining wait
    /// queue and endpoint sender index.
    pub(crate) unsafe fn cancel_waiters<C: KernelConfig>(
        &mut self,
        current: *mut Tcb,
        queue: *mut WaitQueue,
    ) -> Result<()> {
        const WAITERS_PER_BATCH: usize = 8;

        // SAFETY: The internal cleanup capability keeps the object alive and exclusively
        // accessible. This core can still manage queued threads.
        unsafe {
            loop {
                for _ in 0..WAITERS_PER_BATCH {
                    let thread = (*queue).head;
                    if thread.is_null() {
                        return Ok(());
                    }
                    let fault = (*thread).fault.is_pending();
                    self.cancel_ipc(thread);
                    if !fault {
                        (*thread).state = ThreadState::Runnable;
                        self.enqueue_ready(thread);
                    }
                }
                if (*queue).head.is_null() {
                    return Ok(());
                }
                self.check_preemption::<C>(current)?;
            }
        }
    }

    #[inline(always)]
    pub(super) unsafe fn unlink_waiter_head(queue: *mut WaitQueue, thread: *mut Tcb) {
        // SAFETY: Thread is at the head of this core's exclusive queue, with a null predecessor.
        unsafe {
            (*queue).unlink(thread, ptr::null_mut());
            (*thread).wait_queue = ptr::null_mut();
        }
    }

    pub(crate) unsafe fn cancel_ipc(&mut self, thread: *mut Tcb) {
        // SAFETY: Threads, their queues, and Reply chains are maintained by this core. Upon
        // cancellation, dereferencing of already freed objects is avoided.
        unsafe {
            self.dequeue_scheduled(thread);
            Self::cancel_yield(thread);
            let reply = (*thread).reply;
            if reply.is_null() {
                Self::remove_waiter(thread);
                (*thread).state = ThreadState::Inactive;
            } else {
                self.cancel_reply(reply, false);
            }

            (*thread).fault.clear();
        }
    }

    /// Enqueue according to priority, with same-priority tasks ordered by arrival time.
    pub(crate) unsafe fn append_waiter(&mut self, queue: *mut WaitQueue, thread: *mut Tcb) {
        // SAFETY: The thread is not queued yet. The queue and all its existing nodes are valid
        // objects on this core.
        unsafe {
            self.dequeue_ready(thread);
            let sending = (*thread).state == ThreadState::WaitSend;
            let badge = if sending { (*thread).pending_send.badge } else { 0 };
            let priority = (*thread).priority;
            let mut before_badge = ptr::null_mut();
            let mut previous = (*queue).tail;
            let mut next = ptr::null_mut();
            if !previous.is_null() && (*previous).priority < priority {
                let head = (*queue).head;
                if (*head).priority < priority {
                    previous = ptr::null_mut();
                    next = head;
                } else {
                    // Also record the successor of the same badge for
                    // endpoint update senders to index.
                    while (*previous).priority < priority {
                        if badge != 0 && (*previous).pending_send.badge == badge {
                            before_badge = previous;
                        }
                        next = previous;
                        previous = (*previous).wait_links.previous;
                    }
                }
            }
            (*queue).insert_between(previous, next, thread, thread);
            (*thread).wait_queue = queue;
            if sending {
                Endpoint::sender_enqueued(queue, thread, badge, before_badge);
            }
        }
    }

    pub(crate) unsafe fn remove_waiter(thread: *mut Tcb) {
        // SAFETY: Optional wait queue and bidirectional links are maintained by this core. The
        // thread remains always valid.
        unsafe {
            let queue = (*thread).wait_queue;
            if queue.is_null() {
                return;
            }
            Self::unlink_waiter(queue, thread);
            if (*thread).state == ThreadState::WaitSend {
                Endpoint::sender_dequeued(queue, thread);
            }
        }
    }

    /// Break the main queue link. When batch canceling senders, the endpoint updates the badge
    /// index after the batch completes.
    pub(crate) unsafe fn unlink_waiter(queue: *mut WaitQueue, thread: *mut Tcb) {
        // SAFETY: The thread is waiting in this bidirectional wait queue. This core
        // exclusively owns all links.
        unsafe {
            (*queue).unlink(thread, (*thread).wait_links.previous);
            (*thread).wait_queue = ptr::null_mut();
        }
    }
}

#[cfg(test)]
mod tests {
    mod config {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/board.rs"));
    }

    use core::{array, ptr};

    use config::TestBoard;
    use moa_uapi::FaultLabel;

    use crate::kernel::{FaultState, KernelState};
    use crate::object::{Endpoint, Tcb, ThreadState};

    #[test]
    fn endpoint_cancellation_can_resume_after_waiters_are_reordered() {
        let mut kernel = KernelState::test_storage();
        let mut endpoint = Endpoint::new();
        let mut waiters: [Tcb; 11] = array::from_fn(|_| Tcb::new());
        let queue = Endpoint::wait_queue(&raw mut endpoint);
        // SAFETY: Test exclusive endpoints and threads, keeping their addresses
        // valid during queue underflow.
        unsafe {
            for (index, waiter) in waiters.iter_mut().enumerate() {
                waiter.state = ThreadState::WaitSend;
                waiter.pending_send.badge = 1 + (index as u64 % 2);
                kernel.append_waiter(queue, waiter);
            }
            waiters[8].fault = FaultState::exception(0, FaultLabel::Vm, &[0; 3]);
            kernel.sched.reschedule = true;
            assert!(kernel.cancel_waiters::<TestBoard>(ptr::null_mut(), queue).is_err());
            assert!(kernel.syscall.preempted);
            assert_eq!((*queue).head, &raw mut waiters[8]);
            for waiter in &waiters[..8] {
                assert!(waiter.wait_queue.is_null());
                assert_eq!(waiter.state, ThreadState::Runnable);
            }
            kernel.set_priority(ptr::null_mut(), &raw mut waiters[10], 20);
            assert_eq!((*queue).head, &raw mut waiters[10]);
            kernel.cancel_ipc(&raw mut waiters[9]);
            kernel.cancel_waiters::<TestBoard>(ptr::null_mut(), queue).unwrap();

            assert_eq!(waiters[8].state, ThreadState::Inactive);
            assert_eq!(waiters[9].state, ThreadState::Inactive);
            assert_eq!(waiters[10].state, ThreadState::Runnable);
            assert!(waiters.iter().all(|waiter| waiter.wait_queue.is_null()));
            assert!(endpoint.waiters.head.is_null() && endpoint.waiters.tail.is_null());
            assert!(!endpoint.sending);
        }
    }
}
