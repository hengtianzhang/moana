// SPDX-License-Identifier: Apache-2.0
//! Endpoint 的同步会合与阻塞发送状态。

use moa_uapi::CapRights;

use crate::kernel::{KernelState, RawCap};
use crate::object::{Endpoint, EndpointCap, Reply, Tcb, ThreadState};

/// 线程阻塞在 Endpoint 发送队列时保留的参数。
#[repr(C)]
#[derive(Debug)]
pub(crate) struct PendingSend {
    pub(crate) badge: u64,
    rights: CapRights,
    call: bool,
    donate: bool,
    /// 此发送者是非零 badge 环在索引树中的代表。
    pub(crate) badge_leader: bool,
}

impl PendingSend {
    pub(crate) const EMPTY: Self =
        Self { badge: 0, rights: CapRights::NONE, call: false, donate: false, badge_leader: false };
}

impl KernelState {
    /// 投递附带能力时可能更新发送能力所在槽的派生链，进入队列操作前保存能力。
    pub(crate) unsafe fn send_ipc(
        &mut self,
        sender: *mut Tcb,
        cap: RawCap,
        blocking: bool,
        call: bool,
        donate: bool,
    ) {
        // SAFETY: 调用方已验证 Endpoint 能力及写权限，队列和线程由本核独占。
        unsafe {
            let cap = EndpointCap::unchecked_from(&cap);
            let endpoint = cap.endpoint();
            if !(*endpoint).sending && !(*endpoint).waiters.head.is_null() {
                let receiver = (*endpoint).waiters.head;
                let reply = (*receiver).reply;
                Self::remove_waiter(receiver);
                Self::deliver(sender, receiver, endpoint, cap.badge(), cap.rights());
                self.establish_call(sender, receiver, reply, call, donate, cap.rights());
                (*receiver).state = ThreadState::Runnable;
                self.enqueue_ready(receiver);
            } else if blocking {
                (*sender).pending_send = PendingSend {
                    badge: cap.badge(),
                    rights: cap.rights(),
                    call,
                    donate,
                    badge_leader: false,
                };
                (*sender).state = ThreadState::WaitSend;
                self.append_waiter(Endpoint::wait_queue(endpoint), sender);
            }
        }
    }

    pub(crate) unsafe fn receive_ipc(
        &mut self,
        receiver: *mut Tcb,
        endpoint: *mut Endpoint,
        blocking: bool,
        reply: *mut Reply,
    ) {
        // SAFETY: 调用方已验证端点、Read 权限和可选 Reply，所有对象均由本核独占。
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
            if (*endpoint).sending {
                let sender = (*endpoint).waiters.head;
                let rights = (*sender).pending_send.rights;
                Self::remove_waiter(sender);
                Self::deliver(sender, receiver, endpoint, (*sender).pending_send.badge, rights);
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
                self.append_waiter(Endpoint::wait_queue(endpoint), receiver);
            } else {
                (*receiver).frame.user.x[0] = 0;
            }
        }
    }
}
