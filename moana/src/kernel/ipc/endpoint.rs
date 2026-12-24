// SPDX-License-Identifier: Apache-2.0
//! Synchronous rendezvous and blocked send states of an endpoint.

use moa_uapi::CapRights;

use super::ResolvedExtraCaps;
use crate::config::KernelConfig;
use crate::kernel::{KernelState, RawCap};
use crate::object::{Endpoint, EndpointCap, Reply, Tcb, ThreadState};

/// Parameters retained when a thread is blocked on an Endpoint send queue.
#[repr(C)]
#[derive(Debug)]
pub(crate) struct PendingSend {
    pub(crate) badge: u64,
    rights: u8,
    call: bool,
    donate: bool,
    /// This sender represents a non-zero badge in the index tree.
    pub(crate) badge_leader: bool,
}

impl PendingSend {
    pub(crate) const EMPTY: Self =
        Self { badge: 0, rights: 0, call: false, donate: false, badge_leader: false };
}

const _: () = assert!(CapRights::ALL.value() <= u8::MAX as u64);

impl KernelState {
    /// When delivering a capability, updates to the derived chain of the sending capability's slot
    /// may occur. Save the capability before queue operation.
    pub(crate) unsafe fn send_ipc<C: KernelConfig>(
        &mut self,
        sender: *mut Tcb,
        cap: RawCap,
        blocking: bool,
        call: bool,
        donate: bool,
        extra: Option<&ResolvedExtraCaps>,
    ) {
        // SAFETY: Caller has verified Endpoint capability and write permission. The queue and
        // thread are exclusive to this core.
        unsafe {
            let cap = EndpointCap::unchecked_from(&cap);
            let endpoint = cap.endpoint::<C>();
            let queue = Endpoint::wait_queue(endpoint);
            let receiver = (*queue).head;
            if !receiver.is_null() && !(*endpoint).sending {
                let reply = (*receiver).reply;
                let rights = cap.rights();
                Self::unlink_waiter_head(queue, receiver);
                Self::deliver::<C>(sender, receiver, endpoint, cap.badge(), rights, extra);
                self.establish_call(sender, receiver, reply, call, donate, rights);
                (*receiver).state = ThreadState::Runnable;
                self.enqueue_ready(receiver);
            } else if blocking {
                (*sender).pending_send = PendingSend {
                    badge: cap.badge(),
                    rights: cap.rights().value().truncate(),
                    call,
                    donate,
                    badge_leader: false,
                };
                (*sender).state = ThreadState::WaitSend;
                self.append_waiter(queue, sender);
            }
        }
    }

    pub(crate) unsafe fn receive_ipc<C: KernelConfig>(
        &mut self,
        receiver: *mut Tcb,
        endpoint: *mut Endpoint,
        blocking: bool,
        reply: *mut Reply,
    ) {
        // SAFETY: Caller has verified the endpoint, Read permission, and optional Reply. All
        // objects are exclusively owned by this core.
        unsafe {
            if !reply.is_null() && !(*reply).thread.is_null() {
                self.cancel_reply(reply, true);
            }
            let notification = (*receiver).notification;
            if !notification.is_null() && (*notification).pending {
                self.take_signal(receiver, notification);
                return;
            }
            if blocking {
                self.return_notification_sc(receiver);
            }
            let queue = Endpoint::wait_queue(endpoint);
            if (*endpoint).sending {
                let sender = (*queue).head;
                let rights = CapRights::from(u64::from((*sender).pending_send.rights));
                Self::unlink_waiter_head(queue, sender);
                Endpoint::sender_dequeued(queue, sender);
                Self::deliver::<C>(
                    sender,
                    receiver,
                    endpoint,
                    (*sender).pending_send.badge,
                    rights,
                    None,
                );
                self.establish_call(
                    sender,
                    receiver,
                    reply,
                    (*sender).pending_send.call,
                    (*sender).pending_send.donate,
                    rights,
                );
                self.enqueue_ready(sender);
            } else if blocking {
                (*receiver).state = ThreadState::WaitRecv;
                (*receiver).reply = reply;
                if !reply.is_null() {
                    (*reply).thread = receiver;
                }
                self.append_waiter(queue, receiver);
            } else {
                (*receiver).frame.user.x[0] = 0;
            }
        }
    }
}
