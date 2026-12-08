// SPDX-License-Identifier: Apache-2.0
//! MCS 回复对象和调用链。

use core::ptr;

use super::{SchedContext, Tcb};
use crate::kernel::{Cap, CapabilityKind};

/// MCS 回复对象及双向 SC 调用链。
#[repr(C)]
#[derive(Debug)]
pub(crate) struct Reply {
    pub(crate) thread: *mut Tcb,
    pub(crate) previous: *mut Self,
    pub(crate) next: *mut Self,
    pub(crate) sc: *mut SchedContext,
}

impl Reply {
    /// 构造没有调用者的回复对象。
    pub(crate) const fn new() -> Self {
        Self {
            thread: ptr::null_mut(),
            previous: ptr::null_mut(),
            next: ptr::null_mut(),
            sc: ptr::null_mut(),
        }
    }

    /// 把 Reply 压到 SC 调用链顶，只有链顶持有 SC 指针。
    #[inline(always)]
    pub(crate) unsafe fn push(reply: *mut Self, sc: *mut SchedContext) {
        // SAFETY: 调用方独占 SC 的调用链，reply 尚未入链。
        unsafe {
            let previous = (*sc).reply;
            (*reply).previous = previous;
            (*reply).next = ptr::null_mut();
            (*reply).sc = sc;
            if !previous.is_null() {
                (*previous).next = reply;
                (*previous).sc = ptr::null_mut();
            }
            (*sc).reply = reply;
        }
    }

    /// 摘下链顶。正常回复将 SC 交回上一层，取消捐赠时断开原调用链。
    #[inline(always)]
    pub(crate) unsafe fn pop(reply: *mut Self, sc: *mut SchedContext, return_sc: bool) {
        // SAFETY: reply 是本核独占的 SC 链顶，前驱若存在则仍然存活。
        unsafe {
            let previous = (*reply).previous;
            (*sc).reply = if return_sc { previous } else { ptr::null_mut() };
            if !previous.is_null() {
                (*previous).next = ptr::null_mut();
                if return_sc {
                    (*previous).sc = sc;
                }
            }
        }
    }
}

pub(crate) type ReplyCap = Cap<{ CapabilityKind::Reply }>;

impl ReplyCap {
    #[inline(always)]
    pub(crate) const fn reply(&self) -> *mut Reply {
        self.as_raw().pointer()
    }
}
