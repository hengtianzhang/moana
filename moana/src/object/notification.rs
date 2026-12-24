// SPDX-License-Identifier: Apache-2.0
//! Notify object and its pending signals.

use core::ptr;

use super::{SchedContext, Tcb};
use crate::config::KernelConfig;
use crate::kernel::{Cap, CapabilityKind, KernelState, WaitQueue};

/// Notify the object, independently preserve the pending state, zero badge
/// can also be a valid signal.
#[repr(C)]
#[derive(Debug)]
pub(crate) struct Notification {
    pub(crate) waiters: WaitQueue,
    pub(crate) pending: bool,
    /// Valid only when `pending` is true.
    pub(crate) badge: u64,
    pub(crate) bound: *mut Tcb,
    pub(crate) sc: *mut SchedContext,
}

impl Notification {
    #[inline(always)]
    pub(crate) const fn wait_queue(notification: *mut Self) -> *mut WaitQueue {
        const { assert!(core::mem::offset_of!(Notification, waiters) == 0) };
        notification.cast()
    }

    /// Construct a empty notification with no binding.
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

// Retype uses zeroed memory directly as a null notification.
const _: () = {
    let Notification { waiters, pending, badge, bound, sc } = Notification::new();
    assert!(waiters.head.is_null() && waiters.tail.is_null());
    assert!(!pending && badge == 0 && bound.is_null() && sc.is_null());
};

pub(crate) type NotificationCap = Cap<{ CapabilityKind::Notification }>;

impl NotificationCap {
    #[inline(always)]
    pub(crate) const fn notification<C: KernelConfig>(&self) -> *mut Notification {
        self.as_raw().pointer::<C, _>()
    }

    #[inline(always)]
    pub(crate) const fn badge(&self) -> u64 {
        self.as_raw().data()
    }
}

impl KernelState {
    /// When removing the last capability, first dissociate the thread from the scheduling context
    /// and the notification via bidirectional binding.
    pub(crate) unsafe fn detach_notification(notification: *mut Notification) {
        // SAFETY: The slot's capability keeps the notification alive. This core exclusively owns
        // the associated queue and object.
        unsafe {
            let bound = (*notification).bound;
            if !bound.is_null() {
                (*bound).notification = ptr::null_mut();
                (*notification).bound = ptr::null_mut();
            }
            let sc = (*notification).sc;
            if !sc.is_null() {
                (*sc).notification = ptr::null_mut();
                (*notification).sc = ptr::null_mut();
            }
        }
    }
}
