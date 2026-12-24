// SPDX-License-Identifier: Apache-2.0
//! Establish, complete, and cancel Reply relationships, and manage SC handoff
//! within the current call chain.

use core::ptr;

use moa_uapi::CapRights;

use super::ResolvedExtraCaps;
use crate::config::KernelConfig;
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
        // SAFETY: Both sender and optional Reply are valid, and the sender
        // has left the waiting queue.
        unsafe {
            let needs_reply = call || (*sender).fault.is_pending();
            let can_reply = needs_reply && !reply.is_null() && rights.allows_reply_chain();
            if !reply.is_null() {
                (*receiver).reply = ptr::null_mut();
                (*reply).thread = if can_reply { sender } else { ptr::null_mut() };
            }
            if can_reply {
                (*sender).state = ThreadState::WaitReply;
                (*sender).reply = reply;
            } else if needs_reply {
                (*sender).state = ThreadState::Inactive;
                return;
            } else {
                (*sender).state = ThreadState::Runnable;
            }
            let sc = (*sender).sc;
            if donate && !sc.is_null() && (*receiver).sc.is_null() {
                self.dequeue_scheduled(sender);
                if can_reply {
                    Reply::push(reply, sc);
                }
                SchedContext::handoff(sc, sender, receiver);
            }
        }
    }

    pub(crate) unsafe fn send_reply<C: KernelConfig>(
        &mut self,
        sender: *mut Tcb,
        reply: *mut Reply,
        rights: CapRights,
        extra: Option<&ResolvedExtraCaps>,
    ) {
        // SAFETY: The cap has been verified as a valid reply capability. Its call chain is
        // exclusively maintained by this core.
        unsafe {
            let receiver = (*reply).thread;
            if receiver.is_null() || (*receiver).state != ThreadState::WaitReply {
                return;
            }
            let resume = if let Some(label) = (*receiver).fault.label() {
                Self::reply_fault(sender, receiver, label)
            } else {
                Self::deliver::<C>(sender, receiver, ptr::null_mut(), 0, rights, extra);
                true
            };
            self.detach_reply(reply, receiver, true);
            if resume {
                (*receiver).state = ThreadState::Runnable;
                self.enqueue_ready(receiver);
            } else {
                (*receiver).state = ThreadState::Inactive;
            }
        }
    }

    pub(crate) unsafe fn cancel_reply(&mut self, reply: *mut Reply, return_sc: bool) {
        // SAFETY: Reply, associated threads, and bidirectional SC chain links are all
        // kernel-managed valid objects.
        unsafe {
            let thread = (*reply).thread;
            if thread.is_null() {
                return;
            }
            if (*thread).state == ThreadState::WaitRecv {
                Self::remove_waiter(thread);
            }
            self.detach_reply(reply, thread, return_sc);
            (*thread).state = ThreadState::Inactive;
        }
    }

    /// Unbind the Reply and SC link, and let the caller determine the final state of the thread.
    unsafe fn detach_reply(&mut self, reply: *mut Reply, thread: *mut Tcb, return_sc: bool) {
        // SAFETY: Reply is mutually bound with thread, and the entire chain is
        // exclusively owned by this core.
        unsafe {
            let sc = Reply::unlink(reply, return_sc);
            if return_sc && !sc.is_null() && (*thread).sc.is_null() {
                let owner = (*sc).owner;
                if !owner.is_null() {
                    self.dequeue_scheduled(owner);
                }
                SchedContext::handoff(sc, owner, thread);
            }
            (*reply).reset(ptr::null_mut());
            (*thread).reply = ptr::null_mut();
        }
    }
}

#[cfg(test)]
mod tests {
    use core::ptr;

    use moa_uapi::{CapRights, FaultLabel, MessageInfo};

    use crate::kernel::{FaultState, KernelState};
    use crate::object::{Endpoint, Refill, Reply, SchedContext, Tcb, ThreadState};

    mod config {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/board.rs"));
    }

    use config::TestBoard;

    #[test]
    fn reply_completes_or_cancels_the_bound_wait() {
        let mut kernel = KernelState::test_storage();
        let mut caller = Tcb::new();
        let mut server = Tcb::new();
        let mut endpoint = Endpoint::new();
        let mut reply = Reply::new();
        // SAFETY: Test exclusive two threads, endpoints, and reply objects
        // with stable object addresses.
        unsafe {
            kernel.receive_ipc::<TestBoard>(
                &raw mut server,
                &raw mut endpoint,
                true,
                &raw mut reply,
            );
            assert_eq!(endpoint.waiters.head, &raw mut server);
            kernel.cancel_ipc(&raw mut server);
            assert!(endpoint.waiters.head.is_null());
            assert!(server.reply.is_null());
            assert!(reply.thread.is_null());

            for fault in [None, Some(FaultLabel::Vm)] {
                caller.fault = match fault {
                    Some(label) => FaultState::exception(0, label, &[0; 3]),
                    None => FaultState::EMPTY,
                };
                kernel.establish_call(
                    &raw mut caller,
                    &raw mut server,
                    &raw mut reply,
                    true,
                    false,
                    CapRights::ALL,
                );
                server.frame.user.x[1] = MessageInfo::new(17, 1).value();
                server.frame.user.x[2] = 42;
                kernel.send_reply::<TestBoard>(
                    &raw mut server,
                    &raw mut reply,
                    CapRights::GRANT,
                    None,
                );
                assert!(caller.reply.is_null());
                assert!(reply.thread.is_null());
                assert_eq!(caller.fault.label(), fault);
                if fault.is_none() {
                    assert_eq!(caller.state, ThreadState::Runnable);
                    assert_eq!(caller.frame.user.x[2], 42);
                } else {
                    assert_eq!(caller.state, ThreadState::Inactive);
                }
            }
        }
    }

    #[test]
    fn nested_reply_returns_sc_in_order_and_cancellation_breaks_older_chain() {
        let mut first = Tcb::new();
        let mut middle = Tcb::new();
        let mut last = Tcb::new();
        let mut outer = Reply::new();
        let mut inner = Reply::new();
        let mut refills = [Refill::EMPTY; 2];
        let mut kernel = KernelState::test_storage();
        // SAFETY: All threads, Reply, SC, and arrays are exclusively held and address-stable
        // throughout the test period.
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
            assert_eq!(sc.reply, ptr::from_mut(&mut inner));
            kernel.cancel_reply(ptr::from_mut(&mut inner), true);
            assert!(last.sc.is_null());
            assert_eq!(middle.sc, sc_ptr);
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
            assert_eq!(sc.reply, ptr::from_mut(&mut inner));
            kernel.cancel_reply(ptr::from_mut(&mut inner), true);
            assert_eq!(middle.sc, sc_ptr);
            assert!(first.sc.is_null());
            assert!(sc.reply.is_null());
        }
    }
}
