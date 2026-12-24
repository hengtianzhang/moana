// SPDX-License-Identifier: Apache-2.0
//! MCS reply object and call chain.

use core::ptr;

use super::{SchedContext, Tcb};
use crate::config::KernelConfig;
use crate::kernel::{Cap, CapabilityKind};

/// MCS reply object and bidirectional SC call chain.
#[repr(C)]
#[derive(Debug)]
pub(crate) struct Reply {
    pub(crate) thread: *mut Tcb,
    previous: *mut Self,
    // When the low bit is set, this stores the SC held by the head of the chain. Otherwise it
    // stores the next Reply or a null pointer.
    next: *mut (),
}

impl Reply {
    const SC_TAG: usize = 1;

    /// Construct a reply object without a caller.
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

    /// Push Reply to the top of the SC call chain. Only the top of the chain holds the SC pointer.
    #[inline(always)]
    pub(crate) unsafe fn push(reply: *mut Self, sc: *mut SchedContext) {
        // SAFETY: Call chain where the caller exclusively holds SC, reply is associated with a
        // thread waiting for a response but not yet in the call chain.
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

    /// Pop the top of the call stack. Normally, return the SC to the upper layer. When canceling
    /// donation, break the original call chain.
    #[inline(always)]
    pub(crate) unsafe fn pop(reply: *mut Self, sc: *mut SchedContext, return_sc: bool) {
        // SAFETY: This core exclusively owns reply at the head of the SC chain. Its predecessor, if
        // present, is live.
        unsafe {
            let previous = (*reply).previous;
            (*sc).reply = if return_sc { previous } else { ptr::null_mut() };
            if !previous.is_null() {
                (*previous).next = if return_sc { Self::sc_link(sc) } else { ptr::null_mut() };
            }
        }
    }

    /// Remove any chain node. If it is the top of the chain, return its SC.
    #[inline(always)]
    pub(crate) unsafe fn unlink(reply: *mut Self, return_sc: bool) -> *mut SchedContext {
        // SAFETY: Reply and adjacent nodes are both valid. This core exclusively owns all links.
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

    /// When unbinding SC, break the bidirectional references between the chain head and SC.
    pub(crate) const unsafe fn clear_sc(sc: *mut SchedContext) {
        // SAFETY: Caller exclusively owns SC and the live head of the chain.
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
