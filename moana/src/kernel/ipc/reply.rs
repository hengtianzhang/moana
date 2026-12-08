// SPDX-License-Identifier: Apache-2.0
//! 建立、完成和取消 Reply 关系，并管理当前调用链的 SC 交接。

use core::ptr;

use moa_uapi::CapRights;

use crate::kernel::KernelState;
use crate::object::{Reply, SchedContext, Tcb, ThreadState};

impl KernelState {
    pub(super) unsafe fn establish_call(
        &mut self,
        sender: *mut Tcb,
        receiver: *mut Tcb,
        reply: *mut Reply,
        call: bool,
        donate: bool,
        rights: CapRights,
    ) {
        // SAFETY: 双方线程和可选 Reply 均有效，发送方已离开等待队列。
        unsafe {
            if !reply.is_null() {
                (*reply).thread = ptr::null_mut();
                (*receiver).reply = ptr::null_mut();
            }
            if call || (*sender).fault.label.is_some() {
                if reply.is_null() || !rights.allows_reply_chain() {
                    (*sender).state = ThreadState::Inactive;
                    return;
                }
                (*sender).state = ThreadState::WaitReply;
                (*sender).reply = reply;
                (*reply).thread = sender;
            } else {
                (*sender).state = ThreadState::Runnable;
            }
            let sc = (*sender).sc;
            if donate && !sc.is_null() && (*receiver).sc.is_null() {
                self.remove_release(sender);
                self.dequeue_ready(sender);
                if call || (*sender).fault.label.is_some() {
                    Reply::push(reply, sc);
                }
                SchedContext::handoff(sc, sender, receiver);
            }
        }
    }

    pub(crate) unsafe fn send_reply(
        &mut self,
        sender: *mut Tcb,
        reply: *mut Reply,
        rights: CapRights,
    ) {
        // SAFETY: cap 已被检查为有效 Reply 能力，其调用链由本核独占维护。
        unsafe {
            let receiver = (*reply).thread;
            if receiver.is_null() || (*receiver).state != ThreadState::WaitReply {
                return;
            }
            if let Some(label) = (*receiver).fault.label {
                Self::reply_fault(sender, receiver, label);
            } else {
                Self::deliver(sender, receiver, ptr::null_mut(), 0, rights);
            }
            self.cancel_reply(reply, true);
            if (*receiver).fault.label.is_none() {
                (*receiver).state = ThreadState::Runnable;
                self.enqueue_ready(receiver);
            }
        }
    }

    pub(crate) unsafe fn cancel_reply(&mut self, reply: *mut Reply, return_sc: bool) {
        // SAFETY: Reply、关联线程及双向 SC 链链接均为内核维护的有效对象。
        unsafe {
            let thread = (*reply).thread;
            if thread.is_null() {
                return;
            }
            if (*thread).state == ThreadState::WaitRecv {
                Self::remove_waiter(thread);
            }
            let sc = (*reply).sc;
            let previous = (*reply).previous;
            let next = (*reply).next;
            if !sc.is_null() && (*sc).reply == reply {
                Reply::pop(reply, sc, return_sc);
                if return_sc && (*thread).sc.is_null() {
                    let owner = (*sc).owner;
                    if !owner.is_null() {
                        self.remove_release(owner);
                        self.dequeue_ready(owner);
                    }
                    SchedContext::handoff(sc, owner, thread);
                }
            } else if !previous.is_null() {
                (*previous).next = ptr::null_mut();
            }
            if !next.is_null() {
                (*next).previous = ptr::null_mut();
            }
            *reply = Reply::new();
            (*thread).reply = ptr::null_mut();
            (*thread).state = ThreadState::Inactive;
        }
    }
}

#[cfg(test)]
mod tests {
    use core::ptr;

    use moa_uapi::CapRights;

    use crate::kernel::KernelState;
    use crate::object::{Refill, Reply, SchedContext, Tcb, ThreadState};

    #[test]
    fn nested_reply_returns_sc_in_order_and_cancellation_breaks_older_chain() {
        let mut first = Tcb::STOPPED;
        let mut middle = Tcb::STOPPED;
        let mut last = Tcb::STOPPED;
        let mut outer = Reply::new();
        let mut inner = Reply::new();
        let mut refills = [Refill::EMPTY; 2];
        let mut kernel = KernelState::test_storage();
        // SAFETY: 所有线程、Reply、SC 和数组在整个测试期间独占且地址稳定。
        unsafe {
            let mut sc = SchedContext::new(refills.as_mut_ptr(), 2);
            let sc_ptr = ptr::from_mut(&mut sc);
            let first_ptr = ptr::from_mut(&mut first);
            let middle_ptr = ptr::from_mut(&mut middle);
            let last_ptr = ptr::from_mut(&mut last);
            first.sc = sc_ptr;
            sc.owner = first_ptr;
            kernel.establish_call(
                first_ptr,
                middle_ptr,
                ptr::from_mut(&mut outer),
                true,
                true,
                CapRights::ALL,
            );
            kernel.establish_call(
                middle_ptr,
                last_ptr,
                ptr::from_mut(&mut inner),
                true,
                true,
                CapRights::ALL,
            );
            assert_eq!(last.sc, sc_ptr);
            assert!(outer.sc.is_null());
            assert_eq!(inner.sc, sc_ptr);
            kernel.cancel_reply(ptr::from_mut(&mut inner), true);
            assert!(last.sc.is_null());
            assert_eq!(middle.sc, sc_ptr);
            assert_eq!(outer.sc, sc_ptr);
            assert_eq!(sc.reply, ptr::from_mut(&mut outer));
            kernel.cancel_reply(ptr::from_mut(&mut outer), true);
            assert_eq!(first.sc, sc_ptr);
            assert!(middle.sc.is_null());
            assert!(sc.reply.is_null());
            assert_eq!(first.state, ThreadState::Inactive);

            kernel.establish_call(
                first_ptr,
                middle_ptr,
                ptr::from_mut(&mut outer),
                true,
                true,
                CapRights::ALL,
            );
            kernel.establish_call(
                middle_ptr,
                last_ptr,
                ptr::from_mut(&mut inner),
                true,
                true,
                CapRights::ALL,
            );
            kernel.cancel_reply(ptr::from_mut(&mut outer), false);
            assert!(inner.previous.is_null());
            assert_eq!(inner.sc, sc_ptr);
            kernel.cancel_reply(ptr::from_mut(&mut inner), true);
            assert_eq!(middle.sc, sc_ptr);
            assert!(first.sc.is_null());
            assert!(sc.reply.is_null());
        }
    }
}
