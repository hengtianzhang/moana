// SPDX-License-Identifier: Apache-2.0
//! Bidirectional linking embedded in the TCB. The queue type determines the linking
//! field used at compile time.

use core::marker::PhantomData;
use core::ptr;

use crate::object::Tcb;

#[repr(C)]
#[derive(Debug)]
pub(crate) struct ThreadLinks {
    pub(crate) previous: *mut Tcb,
    pub(crate) next: *mut Tcb,
}

impl ThreadLinks {
    pub(crate) const EMPTY: Self = Self { previous: ptr::null_mut(), next: ptr::null_mut() };
}

pub(crate) trait Link {
    unsafe fn links(thread: *mut Tcb) -> *mut ThreadLinks;
}

macro_rules! thread_link {
    ($name:ident, $field:ident) => {
        #[derive(Clone, Copy, Debug)]
        pub(crate) enum $name {}

        impl Link for $name {
            #[inline(always)]
            unsafe fn links(thread: *mut Tcb) -> *mut ThreadLinks {
                // SAFETY: The caller guarantees that thread points to a valid TCB.
                unsafe { &raw mut (*thread).$field }
            }
        }
    };
}

thread_link!(Wait, wait_links);
thread_link!(Ready, ready_links);
thread_link!(Badge, badge_links);

/// Caller exclusively owns a node in the ring and maintains address stability
/// until the member is removed.
pub(crate) trait Ring: Link {
    #[inline(always)]
    unsafe fn singleton(thread: *mut Tcb) {
        unsafe { Self::links(thread).write(ThreadLinks { previous: thread, next: thread }) };
    }

    #[inline(always)]
    unsafe fn insert_before(next: *mut Tcb, thread: *mut Tcb) {
        unsafe {
            let previous = (*Self::links(next)).previous;
            Self::links(thread).write(ThreadLinks { previous, next });
            (*Self::links(previous)).next = thread;
            (*Self::links(next)).previous = thread;
        }
    }

    /// Remove the node and return the original successor. For a single-node cycle, the original
    /// successor is the node itself.
    #[inline(always)]
    unsafe fn remove(thread: *mut Tcb) -> *mut Tcb {
        unsafe {
            let links = Self::links(thread);
            let next = (*links).next;
            if next != thread {
                let previous = (*links).previous;
                (*Self::links(previous)).next = next;
                (*Self::links(next)).previous = previous;
            }
            links.write(ThreadLinks::EMPTY);
            next
        }
    }
}

impl Ring for Ready {}

impl Ring for Badge {}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(crate) struct ThreadQueue<L> {
    pub(crate) head: *mut Tcb,
    pub(crate) tail: *mut Tcb,
    link: PhantomData<L>,
}

impl<L: Link> ThreadQueue<L> {
    pub(crate) const EMPTY: Self =
        Self { head: ptr::null_mut(), tail: ptr::null_mut(), link: PhantomData };

    /// Insert a link between a specified predecessor and successor. When there is a single node,
    /// first and last are equal.
    #[inline(always)]
    pub(crate) unsafe fn insert_between(
        &mut self,
        previous: *mut Tcb,
        next: *mut Tcb,
        first: *mut Tcb,
        last: *mut Tcb,
    ) {
        // SAFETY: Caller exclusively owns all nodes, segment-level links are valid.
        unsafe {
            (*L::links(first)).previous = previous;
            (*L::links(last)).next = next;
            if previous.is_null() {
                self.head = first;
            } else {
                (*L::links(previous)).next = first;
            }
            if next.is_null() {
                self.tail = last;
            } else {
                (*L::links(next)).previous = last;
            }
        }
    }

    /// Remove a node. When it is known to be the head, the caller directly
    /// passes an empty predecessor.
    #[inline(always)]
    pub(crate) unsafe fn unlink(&mut self, thread: *mut Tcb, previous: *mut Tcb) {
        // SAFETY: The thread is in the queue, and `previous` is its current predecessor.
        unsafe {
            let links = L::links(thread);
            let next = (*links).next;
            if previous.is_null() {
                self.head = next;
            } else {
                (*L::links(previous)).next = next;
                (*links).previous = ptr::null_mut();
            }
            if next.is_null() {
                self.tail = previous;
            } else {
                (*L::links(next)).previous = previous;
                (*links).next = ptr::null_mut();
            }
        }
    }
}

pub(crate) type WaitQueue = ThreadQueue<Wait>;

pub(crate) type ReadyQueue = ThreadQueue<Ready>;
