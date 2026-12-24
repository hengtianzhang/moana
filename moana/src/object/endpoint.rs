// SPDX-License-Identifier: Apache-2.0
//! Waiting sender index with non-zero badge, occupies only endpoint and blocked TCB storage.

use core::ptr;

use super::{Tcb, ThreadState};
use crate::config::KernelConfig;
use crate::kernel::{Badge, Cap, CapabilityKind, KernelState, Ring, WaitQueue};
use crate::syscall::Result;

/// Synchronization meeting point: a bidirectional waiting queue ordered by priority.
#[repr(C)]
#[derive(Debug)]
pub(crate) struct Endpoint {
    pub(crate) waiters: WaitQueue,
    /// True if a sender is queued, false if the queue is empty.
    pub(crate) sending: bool,
    pub(super) badges: *mut Tcb,
}

impl Endpoint {
    /// The send thread retrieves the badge index from the queue pointer, preserving the origin of
    /// the complete endpoint pointer.
    #[inline(always)]
    pub(crate) const fn wait_queue(endpoint: *mut Self) -> *mut WaitQueue {
        const { assert!(core::mem::offset_of!(Endpoint, waiters) == 0) };
        endpoint.cast()
    }

    /// Construct an empty endpoint.
    pub(crate) const fn new() -> Self {
        Self { waiters: WaitQueue::EMPTY, sending: false, badges: ptr::null_mut() }
    }

    /// After the sender enters the wait queue, update the endpoint's send state and badge index.
    #[inline(always)]
    pub(crate) unsafe fn sender_enqueued(
        queue: *mut WaitQueue,
        thread: *mut Tcb,
        badge: u64,
        before: *mut Tcb,
    ) {
        // SAFETY: Queue comes from Endpoint::wait_queue, thread has entered the queue.
        // Before is the first sender with the same badge that comes after thread, or null.
        unsafe {
            let endpoint = queue.cast::<Self>();
            (*endpoint).sending = true;
            if badge != 0 {
                (*endpoint).index_sender(thread, badge, before);
            }
        }
    }

    /// After the sender leaves the wait queue, remove the index and clear the send
    /// state when the queue is empty.
    #[inline(always)]
    pub(crate) unsafe fn sender_dequeued(queue: *mut WaitQueue, thread: *mut Tcb) {
        // SAFETY: Queue comes from Endpoint::wait_queue, thread has been
        // removed from the main queue.
        unsafe {
            let endpoint = queue.cast::<Self>();
            let badge = (*thread).pending_send.badge;
            if badge != 0 {
                (*endpoint).unindex_sender(thread, badge);
            }
            if (*queue).head.is_null() {
                (*endpoint).sending = false;
            }
        }
    }

    /// Each layer consumes one bit of badge, with a maximum of 64 edges traversed. Returns the hit
    /// node or insertion position.
    unsafe fn badge_slot(&mut self, badge: u64) -> *mut *mut Tcb {
        let mut slot = &raw mut self.badges;
        let mut bits = badge;
        // SAFETY: Each node in the tree represents a live sender for this endpoint.
        unsafe {
            while !(*slot).is_null() && (**slot).pending_send.badge != badge {
                slot = &raw mut (**slot).badge_children[(bits & 1) as usize];
                bits >>= 1;
            }
        }
        slot
    }

    unsafe fn index_sender(&mut self, thread: *mut Tcb, badge: u64, before: *mut Tcb) {
        // SAFETY: When inserting into the main queue, before points to the first subsequent sender
        // with the same badge or is null.
        unsafe {
            let slot = self.badge_slot(badge);
            let head = *slot;
            if head.is_null() {
                (*thread).badge_children = [ptr::null_mut(); 2];
                (*thread).pending_send.badge_leader = true;
                Badge::singleton(thread);
                *slot = thread;
                return;
            }
            let next = if before.is_null() { head } else { before };
            Badge::insert_before(next, thread);
            // When inserted at the head of the endpoint queue, the thread also appears before all
            // senders of the same badge.
            if before == head || (*thread).wait_links.previous.is_null() {
                Self::replace_badge_leader(slot, head, thread);
            }
        }
    }

    unsafe fn unindex_sender(&mut self, thread: *mut Tcb, badge: u64) {
        // SAFETY: The thread is waiting at this endpoint, and both the tree and the ring with the
        // same badge are exclusively owned by this core.
        unsafe {
            let next = Badge::remove(thread);
            if !(*thread).pending_send.badge_leader {
                return;
            }
            let slot = self.badge_slot(badge);
            if next == thread {
                Self::remove_badge(slot, thread);
            } else {
                Self::replace_badge_leader(slot, thread, next);
            }
        }
    }

    #[inline(always)]
    unsafe fn replace_badge_leader(slot: *mut *mut Tcb, previous: *mut Tcb, next: *mut Tcb) {
        // SAFETY: Slot points to previous, next is the new ring head for the same badge.
        unsafe {
            (*previous).pending_send.badge_leader = false;
            (*next).pending_send.badge_leader = true;
            (*next).badge_children = (*previous).badge_children;
            *slot = next;
        }
    }

    unsafe fn remove_badge(slot: *mut *mut Tcb, head: *mut Tcb) {
        // SAFETY: Slot points to head. Removing a leaf node from the subtree replaces the group
        // head. The common prefix remains valid.
        unsafe {
            (*head).pending_send.badge_leader = false;
            let mut leaf = slot;
            loop {
                let children = &raw mut (**leaf).badge_children;
                let branch = usize::from((*children)[0].is_null());
                let child = &raw mut (*children)[branch];
                if (*child).is_null() {
                    break;
                }
                leaf = child;
            }
            let replacement = *leaf;
            *leaf = ptr::null_mut();
            if replacement != head {
                (*replacement).badge_children = (*head).badge_children;
                *slot = replacement;
            }
        }
    }
}

// Retype to establish an empty endpoint using a storage cleared to zero.
const _: () = {
    let endpoint = Endpoint::new();
    assert!(endpoint.waiters.head.is_null() && endpoint.waiters.tail.is_null());
    assert!(!endpoint.sending && endpoint.badges.is_null());
};

pub(crate) type EndpointCap = Cap<{ CapabilityKind::Endpoint }>;

impl EndpointCap {
    #[inline(always)]
    pub(crate) const fn endpoint<C: KernelConfig>(&self) -> *mut Endpoint {
        self.as_raw().pointer::<C, _>()
    }

    #[inline(always)]
    pub(crate) const fn badge(&self) -> u64 {
        self.as_raw().data()
    }
}

impl KernelState {
    pub(super) unsafe fn cancel_badged_sends<C: KernelConfig>(
        &mut self,
        current: *mut Tcb,
        endpoint: *mut Endpoint,
        badge: u64,
    ) -> Result<()> {
        if badge == 0 {
            return Ok(());
        }
        // SAFETY: The endpoint capability and all threads in this batch are live. Commit the head
        // of the remaining same-badge ring before yielding.
        unsafe {
            let slot = (*endpoint).badge_slot(badge);
            let mut first = *slot;
            if first.is_null() {
                return Ok(());
            }
            let tail = (*first).badge_links.previous;
            loop {
                let mut thread = first;
                for _ in 0..8 {
                    let next = (*thread).badge_links.next;
                    Self::unlink_waiter(Endpoint::wait_queue(endpoint), thread);
                    if (*thread).fault.is_pending() {
                        (*thread).state = ThreadState::Inactive;
                    } else {
                        self.make_ready(thread);
                    }
                    if thread == tail {
                        Endpoint::remove_badge(slot, first);
                        (*endpoint).sending = !(*endpoint).waiters.head.is_null();
                        return Ok(());
                    }
                    thread = next;
                }
                (*tail).badge_links.next = thread;
                (*thread).badge_links.previous = tail;
                Endpoint::replace_badge_leader(slot, first, thread);
                self.check_preemption::<C>(current)?;
                first = thread;
            }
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
    use moa_uapi::LookupError;

    use super::{Endpoint, Tcb, ThreadState};
    use crate::kernel::{FaultState, KernelState};

    #[test]
    fn waiters_keep_fifo_within_each_priority() {
        let mut kernel = KernelState::test_storage();
        for state in [ThreadState::WaitRecv, ThreadState::WaitSend] {
            let mut endpoint = Endpoint::new();
            let mut threads: [Tcb; 7] = array::from_fn(|_| Tcb::new());
            let entries = [(100, 2), (40, 1), (130, 1), (130, 1), (115, 2), (10, 1), (130, 2)];
            // SAFETY: Endpoints and threads are exclusively owned by this test, and queue address
            // stability is guaranteed prior to clearing.
            unsafe {
                for (thread, (priority, badge)) in threads.iter_mut().zip(entries) {
                    thread.state = state;
                    thread.priority = priority;
                    thread.pending_send.badge = badge;
                    kernel.append_waiter(Endpoint::wait_queue(&raw mut endpoint), thread);
                }
                assert_eq!(endpoint.waiters.tail, &raw mut threads[5]);
                for i in [2, 3, 6, 4, 0, 1, 5] {
                    assert_eq!(endpoint.waiters.head, &raw mut threads[i]);
                    assert!(threads[i].wait_links.previous.is_null());
                    KernelState::remove_waiter(endpoint.waiters.head);
                }
                assert!(endpoint.waiters.head.is_null());
                assert!(endpoint.waiters.tail.is_null());
                assert!(endpoint.badges.is_null());
            }
        }
    }

    #[test]
    fn cancellation_resumes_after_queue_changes_in_priority_order() {
        let mut kernel = KernelState::test_storage();
        let mut endpoint = Endpoint::new();
        let mut threads: [Tcb; 32] = array::from_fn(|_| Tcb::new());
        // SAFETY: Two queues and all threads have stable addresses within this test. No threads
        // have SCs to donate.
        unsafe {
            for (i, thread) in threads.iter_mut().enumerate() {
                thread.pending_send.badge = if i % 2 == 0 { 1 } else { 1 << (i / 2) | 2 };
                thread.priority = u8::try_from(i).unwrap();
                thread.state = ThreadState::WaitSend;
                kernel.append_waiter(Endpoint::wait_queue(&raw mut endpoint), thread);
            }
            kernel
                .cancel_badged_sends::<TestBoard>(ptr::null_mut(), &raw mut endpoint, u64::MAX)
                .unwrap();
            kernel.sched.reschedule = true;
            assert!(
                kernel
                    .cancel_badged_sends::<TestBoard>(ptr::null_mut(), &raw mut endpoint, 1)
                    .is_err()
            );
            for (i, thread) in threads.iter().enumerate() {
                assert_eq!(thread.state == ThreadState::Runnable, i % 2 == 0 && i >= 16);
            }
            assert!(threads[14].pending_send.badge_leader);
            assert!(!threads[16].pending_send.badge_leader);
            kernel.suspend_thread(&raw mut threads[14]);
            assert!(threads[12].pending_send.badge_leader);
            assert!(!threads[0].pending_send.badge_leader);
            kernel.set_priority(ptr::null_mut(), &raw mut threads[0], 100);
            assert!(threads[0].pending_send.badge_leader);
            assert!(!threads[12].pending_send.badge_leader);
            threads[2].fault = FaultState::capability(0, 0, false, LookupError::InvalidRoot);
            kernel.cancel_badged_sends::<TestBoard>(ptr::null_mut(), &raw mut endpoint, 1).unwrap();
            assert_eq!(threads[2].state, ThreadState::Inactive);
            assert_eq!(threads[14].state, ThreadState::Inactive);
            for i in (1..32).step_by(2) {
                let badge = threads[i].pending_send.badge;
                assert_eq!(*endpoint.badge_slot(badge), &raw mut threads[i]);
                kernel
                    .cancel_badged_sends::<TestBoard>(ptr::null_mut(), &raw mut endpoint, badge)
                    .unwrap();
                assert!(threads[i].wait_queue.is_null());
            }
            assert!(endpoint.badges.is_null());
            assert!(endpoint.waiters.head.is_null());
            assert!(!endpoint.sending);
        }
    }

    #[test]
    fn leaf_substitution_preserves_long_common_prefix_and_zero_badge() {
        let mut kernel = KernelState::test_storage();
        let mut endpoint = Endpoint::new();
        let mut threads: [Tcb; 65] = array::from_fn(|_| Tcb::new());
        // SAFETY: Deep tree formed by identical low-order prefixes, iteratively removing internal
        // nodes and revalidating all surviving links.
        unsafe {
            for (i, thread) in threads.iter_mut().enumerate() {
                thread.pending_send.badge = if i == 64 { 0 } else { 1 << i };
                thread.state = ThreadState::WaitSend;
                kernel.append_waiter(Endpoint::wait_queue(&raw mut endpoint), thread);
            }
            kernel.cancel_badged_sends::<TestBoard>(ptr::null_mut(), &raw mut endpoint, 0).unwrap();
            for i in 0..64 {
                KernelState::remove_waiter(&raw mut threads[i]);
                assert!((*endpoint.badge_slot(1 << i)).is_null());
                for (j, thread) in threads.iter_mut().enumerate().take(64).skip(i + 1) {
                    assert_eq!(*endpoint.badge_slot(1 << j), ptr::from_mut(thread));
                }
            }
            assert_eq!(endpoint.waiters.head, &raw mut threads[64]);
        }
    }
}
