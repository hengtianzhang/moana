// SPDX-License-Identifier: Apache-2.0
//! 故障投递与回复。故障现场留在原线程内，不创建完整寄存器快照。

use core::ptr;

use moa_time::TimeNs;
use moa_uapi::{BreakpointType, Fault, FaultLabel, LookupError, MessageInfo, UserContext};

use super::tcb::sanitize_context;
use super::{KernelEntry, Tcb, TcbSlot, ThreadState};
use crate::config::KernelConfig;

impl<C: KernelConfig, const RAM_BASE: u64> KernelEntry<'_, C, RAM_BASE> {
    pub(crate) unsafe fn capability_fault(
        &mut self,
        thread: *mut Tcb,
        address: u64,
        receive: bool,
        lookup: LookupError,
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
    pub(crate) unsafe fn raise_exception(
        &mut self,
        label: FaultLabel,
        pc: u64,
        details: &[u64; 3],
    ) {
        // SAFETY: 调用方保证当前线程有效，故障发送只使用已安装并保活的能力。
        unsafe {
            let thread = self.current;
            (*thread).fault = label.value();
            (*thread).fault_pc = pc;
            (*thread).fault_details = *details;
            self.send_fault(thread, false);
        }
    }

    pub(crate) unsafe fn raise_timeout(
        &mut self,
        thread: *mut Tcb,
        badge: u64,
        consumed_ns: TimeNs,
    ) {
        // SAFETY: 调度器在预算耗尽时传入有效线程，不借出已经耗尽的 SC。
        unsafe {
            (*thread).fault = FaultLabel::Timeout.value();
            (*thread).fault_pc = (*thread).frame.elr_el1;
            (*thread).fault_details = [badge, consumed_ns.value(), 0];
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
            self.send_ipc(thread, *cap, true, true, !timeout);
            self.sched.reschedule = true;
        }
    }

    pub(crate) unsafe fn deliver_fault(sender: *mut Tcb, receiver: *mut Tcb, badge: u64) {
        // SAFETY: 双方是不同的有效线程，接收长度受后备 IPC buffer 的可写性限制。
        unsafe {
            let Some(label) = FaultLabel::try_from((*sender).fault) else {
                return;
            };
            let pc = (*sender).fault_pc;
            let [first, second, third] = (*sender).fault_details;
            let limit = if (*receiver).ipc_buffer(true).is_null() { 4 } else { Fault::MAX_MRS };
            (*receiver).frame.x[0] = badge;
            let write = |index, word| (*receiver).write_message_word(index, word);
            let fault = match label {
                FaultLabel::Capability => {
                    let reason = &(*sender).lookup_fault;
                    let info = Fault::encode_capability(
                        pc,
                        (*sender).fault_address,
                        (*sender).fault_receive,
                        reason,
                        limit,
                        write,
                    );
                    (*receiver).frame.x[1] = info.value();
                    return;
                },
                FaultLabel::UnknownSyscall => {
                    let frame = &(*sender).frame;
                    let info = Fault::encode_unknown_syscall(
                        frame.x.first_chunk().unwrap(),
                        frame.x[8],
                        pc,
                        frame.sp_el0,
                        limit,
                        write,
                    );
                    (*receiver).frame.x[1] = info.value();
                    return;
                },
                FaultLabel::UserException => Fault::UserException {
                    pc,
                    sp: (*sender).frame.sp_el0,
                    spsr: (*sender).frame.spsr_el1,
                    esr: first,
                },
                FaultLabel::Timeout => {
                    Fault::Timeout { badge: first, consumed_ns: TimeNs::from(second) }
                },
                FaultLabel::Debug => Fault::Debug {
                    pc,
                    kind: BreakpointType::try_from(first).expect("invalid kernel breakpoint type"),
                    address: second,
                    slot: third,
                },
                FaultLabel::Vm => {
                    Fault::Vm { pc, address: first, esr: second, instruction: third != 0 }
                },
            };
            (*receiver).frame.x[1] = fault.encode(limit, write).value();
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
