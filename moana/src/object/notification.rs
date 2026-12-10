// SPDX-License-Identifier: Apache-2.0
//! 通知对象及其待处理信号。

use core::ptr;

use super::{SchedContext, Tcb};
use crate::config::KernelConfig;
use crate::kernel::{Cap, CapabilityKind, KernelState, WaitQueue};

/// 通知对象，独立保存待处理状态，零 badge 也可以是有效信号。
#[repr(C)]
#[derive(Debug)]
pub(crate) struct Notification {
    pub(crate) waiters: WaitQueue,
    pub(crate) pending: bool,
    /// 仅在 `pending` 为真时有效。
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

    /// 构造未绑定的空通知。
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

// Retype 直接使用已清零的内存作为空通知。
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
    /// 删除最后一份能力时，先解除线程和调度上下文与通知的双向绑定。
    pub(crate) unsafe fn detach_notification(notification: *mut Notification) {
        // SAFETY: 槽的能力仍保活通知，关联队列和对象由本核独占。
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
