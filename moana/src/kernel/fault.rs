// SPDX-License-Identifier: Apache-2.0
//! 故障投递与回复。故障现场留在原线程内，不创建完整寄存器快照。

use core::ptr;

use moa_time::TimeNs;
use moa_uapi::{BreakpointType, FaultLabel, LookupError, MessageInfo};

use super::KernelState;
use crate::object::{Tcb, TcbSlot, ThreadState};
use crate::{object, syscall};

impl KernelState {
    pub(crate) unsafe fn capability_fault<const RAM_BASE: u64>(
        &mut self,
        thread: *mut Tcb,
        address: u64,
        receive: bool,
        lookup: LookupError,
    ) {
        // SAFETY: thread 是当前有效线程，故障元数据由本核独占修改。
        unsafe {
            (*thread).fault = FaultLabel::Capability.value();
            (*thread).fault_pc = (*thread).frame.user.pc.wrapping_sub(4);
            (*thread).fault_address = address;
            (*thread).fault_receive = receive;
            (*thread).lookup_fault = lookup;
            self.send_fault::<RAM_BASE>(thread, FaultLabel::Capability);
        }
    }

    /// 从异常入口投递用户态故障，并选择下一线程。
    ///
    /// # Safety
    ///
    /// 当前线程和全部内核对象必须有效且独占，现场须已保存。
    pub(crate) unsafe fn raise_exception<const RAM_BASE: u64>(
        &mut self,
        thread: *mut Tcb,
        label: FaultLabel,
        pc: u64,
        details: &[u64; 3],
    ) {
        // SAFETY: 调用方保证当前线程有效，故障发送只使用已安装并保活的能力。
        unsafe {
            (*thread).fault = label.value();
            (*thread).fault_pc = pc;
            (*thread).fault_details = *details;
            self.send_fault::<RAM_BASE>(thread, label);
        }
    }

    pub(crate) unsafe fn raise_timeout<const RAM_BASE: u64>(
        &mut self,
        thread: *mut Tcb,
        badge: u64,
        consumed_ns: TimeNs,
    ) {
        // SAFETY: 调度器在预算耗尽时传入有效线程，不借出已经耗尽的 SC。
        unsafe {
            (*thread).fault = FaultLabel::Timeout.value();
            (*thread).fault_pc = (*thread).frame.user.pc;
            (*thread).fault_details = [badge, consumed_ns.value(), 0];
            self.send_fault::<RAM_BASE>(thread, FaultLabel::Timeout);
        }
    }

    unsafe fn send_fault<const RAM_BASE: u64>(&mut self, thread: *mut Tcb, label: FaultLabel) {
        // SAFETY: 内部端点能力已在能力派生链中保活。
        unsafe {
            let cap = match label {
                FaultLabel::Timeout => (*thread).cap(TcbSlot::TimeoutEndpoint),
                FaultLabel::Debug => {
                    let endpoint = (*thread).cap(TcbSlot::DebugEndpoint);
                    if endpoint.can_call_endpoint() {
                        endpoint
                    } else {
                        (*thread).cap(TcbSlot::FaultEndpoint)
                    }
                },
                _ => (*thread).cap(TcbSlot::FaultEndpoint),
            };
            if !cap.can_call_endpoint() {
                (*thread).state = ThreadState::Inactive;
                self.dequeue_ready(thread);
                return;
            }
            self.send_ipc::<RAM_BASE>(thread, *cap, true, true, label != FaultLabel::Timeout);
            self.sched.reschedule = true;
        }
    }

    #[moa_sec_macros::trap]
    pub(crate) unsafe fn deliver_fault(sender: *mut Tcb, receiver: *mut Tcb, badge: u64) {
        // SAFETY: 双方是不同的有效线程，接收长度受后备 IPC buffer 的可写性限制。
        unsafe {
            let Some(label) = FaultLabel::try_from((*sender).fault) else {
                return;
            };
            let pc = (*sender).fault_pc;
            let [first, second, third] = (*sender).fault_details;
            let frame = &mut (*receiver).frame;
            // 只有能力查找故障和未知系统调用可能用到 IPC buffer。
            let words = match label {
                FaultLabel::UserException => {
                    [pc, (*sender).frame.user.sp, (*sender).frame.user.spsr, first]
                },
                FaultLabel::Debug => {
                    let kind =
                        BreakpointType::try_from(first).expect("invalid kernel breakpoint type");
                    [pc, kind.value(), second, third]
                },
                FaultLabel::Vm => [pc, first, second, u64::from(third != 0)],
                FaultLabel::Timeout => {
                    frame.user.x[..4].copy_from_slice(&[
                        badge,
                        MessageInfo::new(label.value(), 2).value(),
                        first,
                        second,
                    ]);
                    return;
                },
                FaultLabel::Capability | FaultLabel::UnknownSyscall => {
                    Self::deliver_extended_fault(sender, receiver, badge, label);
                    return;
                },
            };
            frame.user.x[0] = badge;
            frame.user.x[1] = MessageInfo::new(label.value(), 4).value();
            frame.user.x[2..6].copy_from_slice(&words);
        }
    }

    unsafe fn deliver_extended_fault(
        sender: *mut Tcb,
        receiver: *mut Tcb,
        badge: u64,
        label: FaultLabel,
    ) {
        // SAFETY: 双方是有效的不同线程，IPC buffer 由接收线程的能力保活。
        unsafe {
            let limit = if (*receiver).ipc_buffer(true).is_null() { 4 } else { 11 };
            (*receiver).frame.user.x[0] = badge;
            let mut count = 0;
            let mut write = |word| {
                if count < limit {
                    (*receiver).write_message_word(count, word);
                    count += 1;
                }
            };
            if label == FaultLabel::Capability {
                write((*sender).fault_pc);
                write((*sender).fault_address);
                write(u64::from((*sender).fault_receive));
                syscall::write_lookup_error(&(*sender).lookup_fault, write);
            } else {
                let frame = &(*sender).frame;
                for &word in &frame.user.x[..9] {
                    write(word);
                }
                write((*sender).fault_pc);
                write(frame.user.sp);
            }
            (*receiver).frame.user.x[1] = MessageInfo::new(label.value(), count as u64).value();
        }
    }

    #[moa_sec_macros::trap]
    pub(crate) unsafe fn reply_fault(sender: *mut Tcb, receiver: *mut Tcb) {
        // SAFETY: receiver 正等待故障回复，发送长度和后备 Frame 已经过内核验证。
        unsafe {
            let info = MessageInfo::from((*sender).frame.user.x[1]);
            if info.label() != 0 {
                return;
            }
            let Some(label) = FaultLabel::try_from((*receiver).fault) else {
                return;
            };
            (*receiver).frame.user.pc = (*receiver).fault_pc;
            if info.nr_mrs() != 0 {
                Self::write_fault_reply(sender, receiver, label);
            }
            object::sanitize_context(receiver);
            (*receiver).fault = 0;
        }
    }

    #[cold]
    unsafe fn write_fault_reply(sender: *mut Tcb, receiver: *mut Tcb, label: FaultLabel) {
        // SAFETY: 故障线程与回复线程均由当前核保活，读取长度受 IPC buffer 约束。
        unsafe {
            let count = (*sender).message_length();
            let count = match label {
                FaultLabel::UnknownSyscall => count.min(11),
                FaultLabel::UserException => count.min(3),
                FaultLabel::Debug | FaultLabel::Vm => count.min(1),
                FaultLabel::Timeout => count.min(36),
                FaultLabel::Capability => 0,
            };
            match label {
                FaultLabel::UnknownSyscall => {
                    for index in 0..count {
                        let value = (*sender).message_word(index);
                        match index {
                            0..=8 => (*receiver).frame.user.x[index] = value,
                            9 => (*receiver).frame.user.pc = value,
                            _ => (*receiver).frame.user.sp = value,
                        }
                    }
                },
                FaultLabel::UserException | FaultLabel::Timeout => {
                    let head = (&(*sender).frame.user.x)[2..].first_chunk().unwrap();
                    (*receiver)
                        .frame
                        .write_fault_prefix(count, head, |index| (*sender).message_word(index));
                },
                FaultLabel::Debug | FaultLabel::Vm if count != 0 => {
                    (*receiver).frame.user.pc = (*sender).message_word(0);
                },
                _ => {},
            }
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
