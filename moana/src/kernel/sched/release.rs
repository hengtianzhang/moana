// SPDX-License-Identifier: Apache-2.0
//! Budget wait queue grouped by refill time.

use core::cmp::Ordering;
use core::ptr;

use moa_time::Tick;

use super::ready::ReadyQueues;
use crate::kernel::KernelState;
use crate::kernel::queue::{Ready, Ring};
use crate::object::Tcb;

/// Each AVL node heads a FIFO ring of threads with the same domain, priority and release time. The
/// tree bounds insertion and removal depth. Caching the earliest group lets the scheduler read the
/// next deadline without walking the tree.
#[derive(Debug)]
pub(crate) struct ReleaseQueue {
    root: *mut Tcb,
    first: *mut Tcb,
    /// Tick through which the scheduler has processed releases.
    pub(crate) released_through: Tick,
}

impl ReleaseQueue {
    pub(super) const fn new() -> Self {
        Self { root: ptr::null_mut(), first: ptr::null_mut(), released_through: Tick::ZERO }
    }

    #[inline(always)]
    pub(crate) fn deadline(&self) -> Tick {
        // SAFETY: This queue keeps the group head alive. An empty tree has a null group head.
        unsafe { self.first.as_ref().map_or(Tick::MAX, |group| group.release_at) }
    }

    #[inline(always)]
    pub(super) fn is_due(&self, now: Tick) -> bool {
        // SAFETY: The leader of a non-empty group is kept alive by this queue.
        unsafe { self.first.as_ref().is_some_and(|group| group.release_at <= now) }
    }

    pub(super) unsafe fn insert(&mut self, thread: *mut Tcb, deadline: Tick) {
        // SAFETY: Thread not yet queued. Only the head of the group enters the AVL tree.
        unsafe {
            (*thread).release_at = deadline;
            (*thread).queued = true;
            if self.first.is_null() {
                Self::init_group(thread);
                self.root = thread;
                self.first = thread;
                return;
            }
            match (*thread).release_key().cmp(&(*self.first).release_key()) {
                Ordering::Less => self.first = thread,
                Ordering::Equal => {
                    Ready::insert_before(self.first, thread);
                    return;
                },
                Ordering::Greater => {},
            }
            Self::insert_group(&raw mut self.root, thread);
        }
    }

    pub(super) unsafe fn unlink(&mut self, thread: *mut Tcb) {
        // SAFETY: The thread is in the budget wait queue, with both group and tree links
        // exclusively held by this core.
        unsafe {
            let next = Ready::remove(thread);
            if (*thread).release_height != 0 {
                let replacement = if next == thread { ptr::null_mut() } else { next };
                self.root = Self::remove_group(self.root, thread, replacement);
                if self.first == thread {
                    self.first = if replacement.is_null() {
                        Self::first_group(self.root)
                    } else {
                        replacement
                    };
                }
                (*thread).release_height = 0;
            }
            (*thread).release_at = Tick::ZERO;
            (*thread).queued = false;
        }
    }

    /// Release the first group. The caller must check that its deadline has passed.
    #[inline]
    pub(super) unsafe fn release_due(&mut self, ready: &mut ReadyQueues, now: Tick) {
        // SAFETY: The scheduler exclusively uses two queues. Threads within a group share the same
        // domain, priority, and deadline.
        unsafe {
            let first = self.first;
            if first == self.root && (*first).release_height == 1 {
                ready.insert(first, (*first).ready_links.previous, false);
                (*first).release_height = 0;
                self.root = ptr::null_mut();
                self.first = ptr::null_mut();
                self.released_through = now;
                return;
            }
            self.root = Self::release_prefix(self.root, ready, now);
            self.first = Self::first_group(self.root);
            self.released_through = now;
        }
    }

    #[inline(always)]
    unsafe fn height(node: *const Tcb) -> u8 {
        // SAFETY: All non-null pointers in the tree are kept alive.
        unsafe { node.as_ref().map_or(0, |node| node.release_height) }
    }

    unsafe fn first_group(mut root: *mut Tcb) -> *mut Tcb {
        // SAFETY: Caller keeps the tree alive.
        unsafe {
            while !root.is_null() {
                let left = (*root).release_children[0];
                if left.is_null() {
                    break;
                }
                root = left;
            }
        }
        root
    }

    #[inline(always)]
    unsafe fn update_height(node: *mut Tcb) {
        // SAFETY: The caller provides a non-empty node and two valid subtrees.
        unsafe {
            let left = Self::height((*node).release_children[0]);
            let right = Self::height((*node).release_children[1]);
            (*node).release_height = left.max(right) + 1;
        }
    }

    unsafe fn rotate(root: *mut Tcb, side: usize) -> *mut Tcb {
        // SAFETY: Side points to a non-empty subtree. Promote its root to become the new root node.
        unsafe {
            let child = (*root).release_children[side];
            (*root).release_children[side] = (*child).release_children[1 - side];
            (*child).release_children[1 - side] = root;
            Self::update_height(root);
            Self::update_height(child);
            child
        }
    }

    unsafe fn rebalance(root: *mut Tcb) -> *mut Tcb {
        // SAFETY: Root is non-empty, and the two subtrees satisfy AVL property with height
        // difference at most two.
        unsafe {
            let left = Self::height((*root).release_children[0]);
            let right = Self::height((*root).release_children[1]);
            if left.abs_diff(right) <= 1 {
                (*root).release_height = left.max(right) + 1;
                return root;
            }
            let side = usize::from(right > left);
            let child = (*root).release_children[side];
            if Self::height((*child).release_children[side])
                < Self::height((*child).release_children[1 - side])
            {
                (*root).release_children[side] = Self::rotate(child, 1 - side);
            }
            Self::rotate(root, side)
        }
    }

    #[inline(always)]
    unsafe fn init_group(thread: *mut Tcb) {
        // SAFETY: Caller exclusively owns threads not enqueued.
        unsafe {
            Ready::singleton(thread);
            (*thread).release_children = [ptr::null_mut(); 2];
            (*thread).release_height = 1;
        }
    }

    /// Insert into subtree, return whether the subtree height increases.
    unsafe fn insert_group(slot: *mut *mut Tcb, thread: *mut Tcb) -> bool {
        // SAFETY: Caller exclusively owns the tree and threads not enqueued. At most one subtree is
        // entered per level.
        unsafe {
            let root = *slot;
            if root.is_null() {
                Self::init_group(thread);
                *slot = thread;
                return true;
            }
            let side = match (*thread).release_key().cmp(&(*root).release_key()) {
                Ordering::Less => 0,
                Ordering::Greater => 1,
                Ordering::Equal => {
                    Ready::insert_before(root, thread);
                    return false;
                },
            };
            if !Self::insert_group(&raw mut (*root).release_children[side], thread) {
                return false;
            }
            let old_height = (*root).release_height;
            let balanced = Self::rebalance(root);
            *slot = balanced;
            (*balanced).release_height > old_height
        }
    }

    unsafe fn remove_group(root: *mut Tcb, thread: *mut Tcb, replacement: *mut Tcb) -> *mut Tcb {
        // SAFETY: Thread is the head of a group in the tree. If replacement is non-empty, it
        // belongs to the same group.
        unsafe {
            if root != thread {
                let side = usize::from((*thread).release_key() > (*root).release_key());
                let child = (*root).release_children[side];
                let height = Self::height(child);
                let remaining = Self::remove_group(child, thread, replacement);
                (*root).release_children[side] = remaining;
                return if height == Self::height(remaining) {
                    root
                } else {
                    Self::rebalance(root)
                };
            }
            let left = (*root).release_children[0];
            let right = (*root).release_children[1];
            if !replacement.is_null() {
                (*replacement).release_children = [left, right];
                (*replacement).release_height = (*root).release_height;
                return replacement;
            }
            if left.is_null() {
                return right;
            }
            if right.is_null() {
                return left;
            }
            let successor = Self::first_group(right);
            let right = Self::remove_group(right, successor, ptr::null_mut());
            (*successor).release_children = [left, right];
            Self::rebalance(successor)
        }
    }

    /// Reconnect the left subtree, root, and right subtree into an AVL tree, attaching along the
    /// higher side based on height difference.
    unsafe fn join(left: *mut Tcb, root: *mut Tcb, right: *mut Tcb) -> *mut Tcb {
        // SAFETY: Both subtrees are balanced. All keys in the left subtree are smaller than the
        // root key and all keys in the right subtree are larger.
        unsafe {
            let lh = Self::height(left);
            let rh = Self::height(right);
            if lh > rh + 1 {
                let middle = Self::join((*left).release_children[1], root, right);
                (*left).release_children[1] = middle;
                return Self::rebalance(left);
            }
            if rh > lh + 1 {
                let middle = Self::join(left, root, (*right).release_children[0]);
                (*right).release_children[0] = middle;
                return Self::rebalance(right);
            }
            (*root).release_children = [left, right];
            (*root).release_height = lh.max(rh) + 1;
            root
        }
    }

    /// Release key sequence timeout prefix. Reconnect remaining subtrees only along the boundary
    /// path at the cutoff point.
    unsafe fn release_prefix(root: *mut Tcb, ready: &mut ReadyQueues, now: Tick) -> *mut Tcb {
        // SAFETY: The caller exclusively owns all nodes. Upon expiration, the entire ring segment
        // of the group becomes ready and can be batched into the ready FIFO.
        unsafe {
            if root.is_null() {
                return root;
            }
            let left = (*root).release_children[0];
            let right = (*root).release_children[1];
            let left_remaining = Self::release_prefix(left, ready, now);
            if (*root).release_at > now {
                return Self::join(left_remaining, root, right);
            }
            ready.insert(root, (*root).ready_links.previous, false);
            (*root).release_height = 0;
            Self::release_prefix(right, ready, now)
        }
    }
}

impl KernelState {
    pub(crate) unsafe fn remove_release(&mut self, thread: *mut Tcb) {
        // SAFETY: The caller keeps the thread alive. Remove it from the budget wait queue only
        // after verifying membership.
        unsafe {
            if (*thread).release_at <= self.sched.release.released_through {
                return;
            }
            self.sched.release.unlink(thread);
        }
    }
}

impl Tcb {
    const fn release_key(&self) -> (Tick, u16) {
        (self.release_at, u16::from_be_bytes([self.domain, self.priority]))
    }
}

#[cfg(test)]
mod tests {
    mod config {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/board.rs"));
    }

    use core::{array, ptr};

    use config::TestBoard;
    use moa_time::Tick;

    use super::Tcb;
    use crate::kernel::KernelState;
    use crate::object::{Refill, SchedContext, ThreadState};

    #[test]
    fn release_tree_stays_balanced_after_middle_removals_and_partial_release() {
        fn check(root: *mut Tcb, lower: Tick, upper: Tick) -> u8 {
            // SAFETY: Test maintains validity of all nodes, accessing only nodes within the tree.
            unsafe {
                let Some(node) = root.as_ref() else { return 0 };
                assert!(lower < node.release_at && node.release_at < upper);
                let left = check(node.release_children[0], lower, node.release_at);
                let right = check(node.release_children[1], node.release_at, upper);
                assert!(left.abs_diff(right) <= 1);
                assert_eq!(node.release_height, left.max(right) + 1);
                node.release_height
            }
        }

        let mut kernel = KernelState::test_storage();
        let mut threads: [Tcb; 127] = array::from_fn(|_| Tcb::new());
        let queue = &mut kernel.sched.release;
        // SAFETY: All node addresses remain stable until both queues are drained, and the queues
        // are exclusively held by the test.
        unsafe {
            for (index, thread) in threads.iter_mut().enumerate().rev() {
                queue.insert(thread, Tick::from(index as u64 + 1));
                check(queue.root, Tick::ZERO, Tick::MAX);
            }
            for thread in threads.iter_mut().skip(1).step_by(3) {
                queue.unlink(thread);
                check(queue.root, Tick::ZERO, Tick::MAX);
            }
            for limit in [19, 66, 95, 127] {
                queue.release_due(&mut kernel.sched.ready, Tick::from(limit));
                check(queue.root, Tick::from(limit), Tick::MAX);
            }
        }
        assert_eq!(queue.deadline(), Tick::MAX);
        for (index, thread) in threads.iter_mut().enumerate().filter(|(i, _)| i % 3 != 1) {
            let selected = unsafe { kernel.sched.ready.take_highest(0) };
            assert_eq!(selected, ptr::from_mut(thread), "release order at {index}");
        }
        assert!(kernel.sched.ready.is_empty(0));
    }

    #[test]
    fn simultaneous_refills_append_fifo_and_dispatch_highest_active_priority() {
        let mut kernel = KernelState::test_storage();
        let mut threads: [Tcb; 68] = array::from_fn(|_| Tcb::new());
        let mut refills = [[Refill::EMPTY; 2]; 68];
        // SAFETY: Each thread owns its own SC. All queue and budget data remains address-stable
        // until test completion.
        unsafe {
            let mut sc = refills.each_mut().map(|r| SchedContext::new(r.as_mut_ptr(), 2));
            for i in 0..68 {
                let deadline = match i {
                    0 => 0,
                    67 => 51,
                    _ => 50,
                };
                sc[i].refills.configure(
                    Tick::from(deadline),
                    Tick::from(10),
                    Tick::from(100),
                    2,
                    false,
                    false,
                );
                threads[i].domain = u8::from(i == 65);
                threads[i].priority = if i == 66 { 255 } else { 4 };
                threads[i].state = ThreadState::Runnable;
                kernel.bind_sc(ptr::null_mut(), &raw mut sc[i], &raw mut threads[i]);
            }
            kernel.set_priority(ptr::null_mut(), &raw mut threads[2], 5);
            kernel.cancel_ipc(&raw mut threads[1]);
            kernel.unbind_sc_thread(&raw mut sc[32]);
            assert_eq!(
                kernel.finish_schedule::<TestBoard>(ptr::null_mut(), Tick::from(50)),
                (&raw mut threads[66], Tick::from(51))
            );
            assert_eq!(kernel.sched.ready.domains[1].queues[4].head, &raw mut threads[65]);
            assert_eq!(kernel.sched.ready.domains[0].queues[5].head, &raw mut threads[2]);
            for i in (0..65).filter(|i| ![1, 2, 32].contains(i)) {
                assert_eq!(kernel.sched.ready.domains[0].queues[4].head, &raw mut threads[i]);
                kernel.dequeue_ready(&raw mut threads[i]);
            }
            assert!(kernel.sched.ready.domains[0].queues[4].tail.is_null());
            assert_eq!(
                kernel.finish_schedule::<TestBoard>(&raw mut threads[66], Tick::from(51)).0,
                &raw mut threads[66]
            );
            assert_eq!(kernel.sched.release.first, ptr::null_mut());
            assert_eq!(kernel.sched.ready.domains[0].queues[4].head, &raw mut threads[67]);
        }
    }

    #[test]
    fn release_queue_preserves_equal_deadlines_when_reordered_or_cancelled() {
        let mut kernel = KernelState::test_storage();
        let mut threads: [Tcb; 5] = array::from_fn(|_| Tcb::new());
        let mut refills = [[Refill::EMPTY; 2]; 5];
        // SAFETY: Threads, SCs and refill arrays have stable addresses until the queue drains.
        unsafe {
            let mut contexts = refills.each_mut().map(|r| SchedContext::new(r.as_mut_ptr(), 2));
            for (i, deadline) in [30, 20, 10, 20, 30].into_iter().enumerate() {
                contexts[i].refills.configure(
                    Tick::from(deadline),
                    Tick::from(1),
                    Tick::from(100),
                    2,
                    false,
                    false,
                );
                threads[i].state = ThreadState::Runnable;
                kernel.bind_sc(ptr::null_mut(), &raw mut contexts[i], &raw mut threads[i]);
            }
            assert_eq!(kernel.next_deadline(ptr::null_mut()), Tick::from(10));
            kernel.unbind_sc_thread(&raw mut contexts[4]);
            assert_ne!(threads[0].release_height, 0);
            let ready = contexts[0].refills.configure(
                Tick::from(20),
                Tick::from(1),
                Tick::from(100),
                2,
                false,
                false,
            );
            kernel.refresh_sc_owner(ptr::null_mut(), &raw mut threads[0], ready);
            for (index, deadline) in [(2, 10), (1, 20), (3, 20), (0, 20)] {
                let first = kernel.sched.release.first;
                assert_eq!(first, &raw mut threads[index]);
                assert_eq!(kernel.next_deadline(ptr::null_mut()), Tick::from(deadline));
                kernel.remove_release(first);
            }
            assert_eq!(kernel.sched.release.first, ptr::null_mut());
            assert_eq!(kernel.sched.release.root, ptr::null_mut());
            assert_eq!(kernel.next_deadline(ptr::null_mut()), Tick::MAX);
        }
    }
}
