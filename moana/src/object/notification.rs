// SPDX-License-Identifier: Apache-2.0
//! 通知对象及其待处理信号。

use core::ptr;

use super::{SchedulingContext, Tcb};
use crate::kernel::WaitQueue;

/// 通知对象，独立保存待处理状态，零 badge 也可以是有效信号。
#[repr(C)]
#[derive(Debug)]
pub(crate) struct Notification {
    pub(crate) waiters: WaitQueue,
    pub(crate) pending: bool,
    pub(crate) badge: u64,
    pub(crate) bound: *mut Tcb,
    pub(crate) sc: *mut SchedulingContext,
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
