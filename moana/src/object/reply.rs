// SPDX-License-Identifier: Apache-2.0
//! MCS 回复对象和调用链。

use core::ptr;

use super::{SchedContext, Tcb};
use crate::config::KernelConfig;
use crate::kernel::{Cap, CapabilityKind};

/// MCS 回复对象及双向 SC 调用链。
#[repr(C)]
#[derive(Debug)]
pub(crate) struct Reply {
    pub(crate) thread: *mut Tcb,
    previous: *mut Self,
    // 低位为一时存链顶持有的 SC，否则是后继 Reply 或空指针。
    next: *mut (),
}

impl Reply {
    const SC_TAG: usize = 1;

    /// 构造没有调用者的回复对象。
    pub(crate) const fn new() -> Self {
        Self { thread: ptr::null_mut(), previous: ptr::null_mut(), next: ptr::null_mut() }
    }

    #[inline(always)]
    pub(crate) const fn reset(&mut self, thread: *mut Tcb) {
        *self = Self { thread, ..Self::new() };
    }

    #[inline(always)]
    fn sc_link(sc: *mut SchedContext) -> *mut () {
        sc.cast::<()>().map_addr(|addr| addr | Self::SC_TAG)
    }

    /// 把 Reply 压到 SC 调用链顶，只有链顶持有 SC 指针。
    #[inline(always)]
    pub(crate) unsafe fn push(reply: *mut Self, sc: *mut SchedContext) {
        // SAFETY: 调用方独占 SC 的调用链，reply 关联等待回复的线程且尚未入链。
        unsafe {
            let previous = (*sc).reply;
            (*reply).previous = previous;
            (*reply).next = Self::sc_link(sc);
            if !previous.is_null() {
                (*previous).next = reply.cast();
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
                (*previous).next = if return_sc { Self::sc_link(sc) } else { ptr::null_mut() };
            }
        }
    }

    /// 摘除任意链节点，若它是链顶则返回其 SC。
    #[inline(always)]
    pub(crate) unsafe fn unlink(reply: *mut Self, return_sc: bool) -> *mut SchedContext {
        // SAFETY: reply 和相邻节点均有效，本核独占全部链接。
        unsafe {
            let next = (*reply).next;
            if next.addr() & Self::SC_TAG != 0 {
                let sc = next.map_addr(|addr| addr & !Self::SC_TAG).cast();
                Self::pop(reply, sc, return_sc);
                return sc;
            }
            let previous = (*reply).previous;
            if !previous.is_null() {
                (*previous).next = ptr::null_mut();
            }
            if !next.is_null() {
                (*next.cast::<Self>()).previous = ptr::null_mut();
            }
            ptr::null_mut()
        }
    }

    /// 解绑 SC 时断开链顶与 SC 的双向引用。
    pub(crate) const unsafe fn clear_sc(sc: *mut SchedContext) {
        // SAFETY: 调用方独占 SC 和仍存活的链顶。
        unsafe {
            let reply = (*sc).reply;
            if !reply.is_null() {
                (*reply).next = ptr::null_mut();
                (*sc).reply = ptr::null_mut();
            }
        }
    }
}

const _: () = {
    assert!(size_of::<Reply>() == 3 * size_of::<usize>());
    assert!(align_of::<Reply>() & Reply::SC_TAG == 0);
    assert!(align_of::<SchedContext>() & Reply::SC_TAG == 0);
};

pub(crate) type ReplyCap = Cap<{ CapabilityKind::Reply }>;

impl ReplyCap {
    #[inline(always)]
    pub(crate) const fn reply<C: KernelConfig>(&self) -> *mut Reply {
        self.as_raw().pointer::<C, _>()
    }
}
