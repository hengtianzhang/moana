// SPDX-License-Identifier: Apache-2.0
//! 按线程优先级管理 IPC 等待队列及取消等待。

use core::ptr;

use crate::kernel::{KernelState, ThreadLinks, WaitQueue};
use crate::object::{Endpoint, Tcb, ThreadState};

impl KernelState {
    pub(crate) unsafe fn cancel_waiters(&mut self, queue: *mut WaitQueue) {
        // SAFETY: 销毁对象时队列及索引已不再使用，各线程仍由本核保活。
        unsafe {
            let mut thread = (*queue).head;
            *queue = WaitQueue::EMPTY;
            while !thread.is_null() {
                let next = (*thread).wait_links.next;
                (*thread).wait_links = ThreadLinks::EMPTY;
                (*thread).wait_queue = ptr::null_mut();
                if (*thread).state == ThreadState::WaitSend && (*thread).pending_send.badge != 0 {
                    (*thread).pending_send.badge_leader = false;
                    (*thread).badge_links = ThreadLinks::EMPTY;
                }
                let fault = (*thread).fault.label;
                self.cancel_ipc(thread);
                if fault.is_none() {
                    (*thread).state = ThreadState::Runnable;
                    self.enqueue_ready(thread);
                }
                thread = next;
            }
        }
    }

    #[inline(always)]
    pub(super) unsafe fn unlink_waiter_head(queue: *mut WaitQueue, thread: *mut Tcb) {
        // SAFETY: thread 是本核独占队列的队首，前驱为空。
        unsafe {
            (*queue).unlink(thread, ptr::null_mut());
            (*thread).wait_queue = ptr::null_mut();
        }
    }

    pub(crate) unsafe fn cancel_ipc(&mut self, thread: *mut Tcb) {
        // SAFETY: thread 及其队列、Reply 链由本核维护，取消不解引用已经释放的对象。
        unsafe {
            self.dequeue_scheduled(thread);
            self.cancel_yield(thread);
            let reply = (*thread).reply;
            if reply.is_null() {
                Self::remove_waiter(thread);
                (*thread).state = ThreadState::Inactive;
            } else {
                self.cancel_reply(reply, false);
            }

            (*thread).fault.label = None;
        }
    }

    /// 按优先级入队，同优先级按到达顺序排列。
    pub(crate) unsafe fn append_waiter(&mut self, queue: *mut WaitQueue, thread: *mut Tcb) {
        // SAFETY: 线程尚未排队，queue 和所有既有节点均为有效的本核对象。
        unsafe {
            self.dequeue_ready(thread);
            let sending = (*thread).state == ThreadState::WaitSend;
            let badge = if sending { (*thread).pending_send.badge } else { 0 };
            let priority = (*thread).priority;
            let mut before_badge = ptr::null_mut();
            let mut previous = (*queue).tail;
            let mut next = ptr::null_mut();
            if !previous.is_null() && (*previous).priority < priority {
                let head = (*queue).head;
                if (*head).priority < priority {
                    previous = ptr::null_mut();
                    next = head;
                } else {
                    // 顺便记录同 badge 的后继，供端点更新发送者索引。
                    while (*previous).priority < priority {
                        if badge != 0 && (*previous).pending_send.badge == badge {
                            before_badge = previous;
                        }
                        next = previous;
                        previous = (*previous).wait_links.previous;
                    }
                }
            }
            (*queue).insert_between(previous, next, thread, thread);
            (*thread).wait_queue = queue;
            if sending {
                Endpoint::sender_enqueued(queue, thread, badge, before_badge);
            }
        }
    }

    pub(crate) unsafe fn remove_waiter(thread: *mut Tcb) {
        // SAFETY: 可选等待队列及双向链接由本核维护，thread 始终有效。
        unsafe {
            let queue = (*thread).wait_queue;
            if queue.is_null() {
                return;
            }
            Self::unlink_waiter(queue, thread);
            if (*thread).state == ThreadState::WaitSend {
                Endpoint::sender_dequeued(queue, thread);
            }
        }
    }

    /// 解除主队列链接，批量取消发送者时由端点在批次结束后更新 badge 索引。
    pub(crate) unsafe fn unlink_waiter(queue: *mut WaitQueue, thread: *mut Tcb) {
        // SAFETY: thread 在此双向等待队列中。本核独占所有链接。
        unsafe {
            (*queue).unlink(thread, (*thread).wait_links.previous);
            (*thread).wait_queue = ptr::null_mut();
        }
    }
}
