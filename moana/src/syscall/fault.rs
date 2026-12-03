// SPDX-License-Identifier: Apache-2.0
//! 故障投递与回复。故障现场留在原线程内，不创建完整寄存器快照。

use core::ptr;

use moa_uapi::{FaultLabel, MessageInfo, UserContext};

use super::tcb::sanitize_context;
use super::{InvocationError, KernelEntry, Tcb, TcbSlot, ThreadState};
use crate::config::KernelConfig;

impl<C: KernelConfig, const RAM_BASE: u64> KernelEntry<'_, C, RAM_BASE> {
    pub(crate) unsafe fn capability_fault(
        &mut self,
        thread: *mut Tcb,
        address: u64,
        receive: bool,
        lookup: InvocationError,
    ) {
        // SAFETY: thread 是当前有效线程，故障元数据由本核独占修改。
        unsafe {
            (*thread).fault = FaultLabel::Capability.value();
            (*thread).fault_pc = (*thread).frame.elr_el1.wrapping_sub(4);
            (*thread).fault_address = address;
            (*thread).fault_receive = receive;
            (*thread).lookup_fault = lookup;
            self.send_fault(thread, false);
        }
    }

    /// 从异常入口投递用户态故障，并选择下一线程。
    ///
    /// # Safety
    ///
    /// 当前线程和全部内核对象必须有效且独占，现场须已保存。
    pub(crate) unsafe fn raise_exception(&mut self, label: FaultLabel, pc: u64, details: [u64; 3]) {
        // SAFETY: 调用方保证当前线程有效，故障发送只使用已安装并保活的能力。
        unsafe {
            let thread = self.current;
            (*thread).fault = label.value();
            (*thread).fault_pc = pc;
            (*thread).fault_details = details;
            self.send_fault(thread, false);
        }
    }

    pub(crate) unsafe fn raise_timeout(&mut self, thread: *mut Tcb, badge: u64, consumed_ns: u64) {
        // SAFETY: 调度器在预算耗尽时传入有效线程，不借出已经耗尽的 SC。
        unsafe {
            (*thread).fault = FaultLabel::Timeout.value();
            (*thread).fault_pc = (*thread).frame.elr_el1;
            (*thread).fault_details = [badge, consumed_ns, 0];
            self.send_fault(thread, true);
        }
    }

    unsafe fn send_fault(&mut self, thread: *mut Tcb, timeout: bool) {
        // SAFETY: TCB 持有的内部能力已经派生并保活，失效能力只会导致线程停止。
        unsafe {
            let cap = if timeout {
                (*thread).cap(TcbSlot::TimeoutEndpoint)
            } else {
                (*thread).cap(TcbSlot::FaultEndpoint)
            };
            if !cap.can_call_endpoint() {
                (*thread).state = ThreadState::Inactive;
                self.dequeue_ready(thread);
                return;
            }
            self.send_ipc(thread, cap, true, true, !timeout);
            self.sched.reschedule = true;
        }
    }

    pub(crate) unsafe fn deliver_fault(sender: *mut Tcb, receiver: *mut Tcb, badge: u64) {
        // SAFETY: 双方是不同的有效线程，接收长度受后备 IPC buffer 的可写性限制。
        unsafe {
            let Some(label) = FaultLabel::try_from((*sender).fault) else {
                return;
            };
            let count = match label {
                FaultLabel::Capability => 2 + (*sender).lookup_fault.length,
                FaultLabel::UnknownSyscall => 11,
                FaultLabel::UserException | FaultLabel::Debug | FaultLabel::Vm => 4,
                FaultLabel::Timeout => 2,
            };
            let count = count.min(if (*receiver).ipc_buffer(true).is_null() { 4 } else { 122 });
            for index in 0..count {
                let word = match label {
                    FaultLabel::Capability => match index {
                        0 => (*sender).fault_pc,
                        1 => (*sender).fault_address,
                        2 => u64::from((*sender).fault_receive),
                        _ => (*sender).lookup_fault.words[index - 2],
                    },
                    FaultLabel::UnknownSyscall => match index {
                        0..=8 => (*sender).frame.x[index],
                        9 => (*sender).fault_pc,
                        _ => (*sender).frame.sp_el0,
                    },
                    FaultLabel::UserException => match index {
                        0 => (*sender).fault_pc,
                        1 => (*sender).frame.sp_el0,
                        2 => (*sender).frame.spsr_el1,
                        _ => (*sender).fault_details[0],
                    },
                    FaultLabel::Debug | FaultLabel::Vm => {
                        if index == 0 {
                            (*sender).fault_pc
                        } else {
                            (*sender).fault_details[index - 1]
                        }
                    },
                    FaultLabel::Timeout => (*sender).fault_details[index],
                };
                (*receiver).write_message_word(index, word);
            }
            (*receiver).frame.x[0] = badge;
            (*receiver).frame.x[1] = MessageInfo::new(label.value(), 0, 0, count as u64).value();
        }
    }

    pub(crate) unsafe fn reply_fault(sender: *mut Tcb, receiver: *mut Tcb) {
        // SAFETY: receiver 正等待故障回复，发送长度和后备 Frame 已经过内核验证。
        unsafe {
            if MessageInfo::from((*sender).frame.x[1]).label() != 0 {
                return;
            }
            let Some(label) = FaultLabel::try_from((*receiver).fault) else {
                return;
            };
            (*receiver).frame.elr_el1 = (*receiver).fault_pc;
            let count = (*sender).message_length();
            let count = match label {
                FaultLabel::UnknownSyscall => count.min(11),
                FaultLabel::UserException => count.min(3),
                FaultLabel::Debug | FaultLabel::Vm => count.min(1),
                FaultLabel::Timeout => count.min(usize::try_from(UserContext::WORDS).unwrap()),
                FaultLabel::Capability => 0,
            };
            for index in 0..count {
                let value = (*sender).message_word(index);
                match label {
                    FaultLabel::UnknownSyscall => match index {
                        0..=8 => (*receiver).frame.x[index] = value,
                        9 => (*receiver).frame.elr_el1 = value,
                        _ => (*receiver).frame.sp_el0 = value,
                    },
                    FaultLabel::UserException | FaultLabel::Timeout => {
                        *(*receiver).frame.abi_word_mut(index) = value;
                    },
                    FaultLabel::Debug | FaultLabel::Vm => (*receiver).frame.elr_el1 = value,
                    FaultLabel::Capability => {},
                }
            }
            sanitize_context(receiver);
            (*receiver).fault = 0;
        }
    }

    pub(crate) unsafe fn cancel_ipc(&mut self, thread: *mut Tcb) {
        // SAFETY: thread 及其队列、Reply 链由本核维护，取消不解引用已经释放的对象。
        unsafe {
            self.dequeue_ready(thread);
            self.remove_release(thread);
            self.cancel_yield(thread);
            Self::remove_waiter(thread);
            if !(*thread).reply.is_null() {
                self.cancel_reply((*thread).reply, false);
            }
            (*thread).reply = ptr::null_mut();
            (*thread).fault = 0;
            (*thread).state = ThreadState::Inactive;
        }
    }
}
