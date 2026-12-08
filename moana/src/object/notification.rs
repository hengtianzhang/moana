// SPDX-License-Identifier: Apache-2.0
//! 通知对象及其待处理信号。

use core::ptr;

use super::{SchedContext, Tcb};
use crate::kernel::{Cap, CapabilityKind, KernelState, WaitQueue};

/// 通知对象，独立保存待处理状态，零 badge 也可以是有效信号。
#[repr(C)]
#[derive(Debug)]
pub(crate) struct Notification {
    pub(crate) waiters: WaitQueue,
    pub(crate) pending: bool,
    pub(crate) badge: u64,
    pub(crate) bound: *mut Tcb,
    pub(crate) sc: *mut SchedContext,
}

impl Notification {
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

pub(crate) type NotificationCap = Cap<{ CapabilityKind::Notification }>;

impl NotificationCap {
    #[inline(always)]
    pub(crate) const fn notification(&self) -> *mut Notification {
        self.as_raw().pointer()
    }

    #[inline(always)]
    pub(crate) const fn badge(&self) -> u64 {
        self.as_raw().data()
    }
}

impl KernelState {
    /// 删除最后一份通知能力时，取消等待并解除线程和调度上下文的绑定。
    pub(crate) unsafe fn finalise_notification(&mut self, notification: *mut Notification) {
        // SAFETY: 槽的能力仍保活通知，关联队列和对象由本核独占。
        unsafe {
            self.cancel_waiters(&raw mut (*notification).waiters);
            if !(*notification).bound.is_null() {
                (*(*notification).bound).notification = ptr::null_mut();
                (*notification).bound = ptr::null_mut();
            }
            if !(*notification).sc.is_null() {
                (*(*notification).sc).notification = ptr::null_mut();
                (*notification).sc = ptr::null_mut();
            }
        }
    }
}
