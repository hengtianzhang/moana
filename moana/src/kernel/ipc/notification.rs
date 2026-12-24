// SPDX-License-Identifier: Apache-2.0
//! Merge notification signals, wake receivers and lend or reclaim scheduling contexts.

use core::ptr;

use crate::kernel::KernelState;
use crate::object::{Notification, Tcb, ThreadState};

impl KernelState {
    pub(crate) unsafe fn send_signal(&mut self, notification: *mut Notification, badge: u64) {
        // SAFETY: Notifications and their thread links are valid, and the caller has
        // verified the send capability.
        unsafe {
            if (*notification).pending {
                (*notification).badge |= badge;
                return;
            }
            let queue = &raw mut (*notification).waiters;
            let mut receiver = (*queue).head;
            if receiver.is_null() {
                let bound = (*notification).bound;
                if !bound.is_null() && (*bound).state == ThreadState::WaitRecv {
                    receiver = bound;
                    Self::remove_waiter(receiver);
                }
            } else {
                Self::unlink_waiter_head(queue, receiver);
            }
            if receiver.is_null() {
                (*notification).badge = badge;
                (*notification).pending = true;
                return;
            }
            let reply = (*receiver).reply;
            if !reply.is_null() {
                (*reply).thread = ptr::null_mut();
                (*receiver).reply = ptr::null_mut();
            }
            (*receiver).frame.user.x[0] = badge;
            self.donate_notification_sc(receiver, notification);
            self.make_ready(receiver);
        }
    }

    pub(crate) unsafe fn receive_signal(
        &mut self,
        receiver: *mut Tcb,
        notification: *mut Notification,
        blocking: bool,
    ) {
        // SAFETY: Capability and binding ownership are verified, and notification along with its
        // queue are exclusive to this core.
        unsafe {
            if (*notification).pending {
                self.take_signal(receiver, notification);
            } else if blocking {
                self.return_notification_sc(receiver);
                (*receiver).state = ThreadState::WaitNtfn;
                self.append_waiter(&raw mut (*notification).waiters, receiver);
            } else {
                (*receiver).frame.user.x[0] = 0;
            }
        }
    }

    pub(crate) unsafe fn take_signal(
        &mut self,
        receiver: *mut Tcb,
        notification: *mut Notification,
    ) {
        // SAFETY: The caller guarantees that the notification signal is already present, and both
        // the receiver and the notification are valid.
        unsafe {
            (*receiver).frame.user.x[0] = (*notification).badge;
            (*notification).pending = false;
            self.donate_notification_sc(receiver, notification);
        }
    }

    unsafe fn donate_notification_sc(
        &mut self,
        receiver: *mut Tcb,
        notification: *mut Notification,
    ) {
        // SAFETY: Notification is valid with its optional SC binding, and thread linkage is
        // exclusive to this core.
        unsafe {
            let sc = (*notification).sc;
            if (*receiver).sc.is_null()
                && !sc.is_null()
                && (*sc).owner.is_null()
                && (*sc).refills.ready(self.sched.accounted_at)
            {
                (*sc).owner = receiver;
                (*receiver).sc = sc;
            }
        }
    }

    pub(super) unsafe fn return_notification_sc(&mut self, thread: *mut Tcb) {
        // SAFETY: The thread and its SC are exclusively owned by this core and do not access
        // nonexistent bindings.
        unsafe {
            let sc = (*thread).sc;
            if !sc.is_null() && !(*sc).notification.is_null() && (*(*sc).notification).sc == sc {
                self.dequeue_scheduled(thread);
                (*sc).owner = ptr::null_mut();
                (*thread).sc = ptr::null_mut();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use core::{array, ptr};

    use crate::kernel::KernelState;
    use crate::object::{Notification, Tcb, ThreadState};

    #[test]
    fn notification_reorders_cancels_and_delivers_to_waiters() {
        let mut kernel = KernelState::test_storage();
        let mut notification = Notification::new();
        let mut threads: [Tcb; 3] = array::from_fn(|_| Tcb::new());
        // SAFETY: This test has exclusive access to notification and waiting threads until the last
        // waiter is dequeued.
        unsafe {
            for thread in &mut threads {
                kernel.receive_signal(thread, &raw mut notification, true);
            }
            kernel.set_priority(ptr::null_mut(), &raw mut threads[2], 10);
            assert_eq!(notification.waiters.head, &raw mut threads[2]);
            kernel.cancel_ipc(&raw mut threads[0]);
            assert!(threads[0].wait_queue.is_null());
            kernel.send_signal(&raw mut notification, 42);
            assert_eq!(threads[2].frame.user.x[0], 42);
            assert_eq!(threads[2].state, ThreadState::Runnable);
            assert_eq!(notification.waiters.head, &raw mut threads[1]);
            kernel.cancel_ipc(&raw mut threads[1]);
            assert!(notification.waiters.head.is_null());
            assert!(notification.waiters.tail.is_null());
            kernel.send_signal(&raw mut notification, 7);
            assert!(notification.pending);
            assert_eq!(notification.badge, 7);
        }
    }
}
