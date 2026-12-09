// SPDX-License-Identifier: Apache-2.0
//! 故障投递与回复。故障现场留在原线程内，不创建完整寄存器快照。

use moa_time::TimeNs;
use moa_uapi::{FaultLabel, LookupError, MessageInfo};

use super::{KernelState, RawCap};
use crate::object::{Tcb, TcbSlot, ThreadState};
use crate::syscall;

/// 原线程保存的故障记录。标签为空时没有待处理故障。
#[repr(C)]
#[derive(Debug)]
pub(crate) struct FaultState {
    pub(crate) label: Option<FaultLabel>,
    pub(crate) pc: u64,
    address: u64,
    details: [u64; 3],
    lookup: LookupError,
    receive: bool,
}

impl FaultState {
    pub(crate) const EMPTY: Self = Self {
        label: None,
        pc: 0,
        address: 0,
        details: [0; 3],
        lookup: LookupError::InvalidRoot,
        receive: false,
    };

    /// 初始化清零存储中的枚举字段。
    ///
    /// # Safety
    /// `state` 须指向已清零、对齐且独占的 `FaultState` 存储。
    #[inline(always)]
    pub(crate) const unsafe fn init_zeroed(state: *mut Self) {
        // SAFETY: 通过原始指针写字段，写入前不读取枚举。
        unsafe {
            (&raw mut (*state).label).write(Self::EMPTY.label);
            (&raw mut (*state).lookup).write(Self::EMPTY.lookup);
        }
    }
}

impl Tcb {
    /// 超时只检查专用端点。调试端点不可用时，检查普通故障端点。
    #[inline(always)]
    pub(super) fn fault_endpoint(&self, label: FaultLabel) -> Option<&RawCap> {
        if label == FaultLabel::Timeout {
            let endpoint = self.cap(TcbSlot::TimeoutEndpoint);
            return endpoint.can_call_endpoint().then_some(endpoint);
        }

        if label == FaultLabel::Debug {
            let endpoint = self.cap(TcbSlot::DebugEndpoint);
            if endpoint.can_call_endpoint() {
                return Some(endpoint);
            }
        }

        let endpoint = self.cap(TcbSlot::FaultEndpoint);
        endpoint.can_call_endpoint().then_some(endpoint)
    }
}

impl KernelState {
    /// 记录查找失败的能力地址和具体原因，并投递能力故障。
    pub(crate) unsafe fn capability_fault(
        &mut self,
        thread: *mut Tcb,
        address: u64,
        receive: bool,
        lookup: LookupError,
    ) {
        // SAFETY: thread 是当前有效线程，故障元数据由本核独占修改。
        unsafe {
            (*thread).fault.label = Some(FaultLabel::Capability);
            (*thread).fault.pc = (*thread).frame.fault_ip();
            (*thread).fault.address = address;
            (*thread).fault.receive = receive;
            (*thread).fault.lookup = lookup;
            self.send_fault(thread, FaultLabel::Capability);
        }
    }

    /// 保存异常指令地址及详情，并投递用户态故障。
    ///
    /// # Safety
    ///
    /// 当前线程和全部内核对象必须有效且独占，现场须已保存。
    pub(crate) unsafe fn raise_exception(
        &mut self,
        thread: *mut Tcb,
        label: FaultLabel,
        pc: u64,
        details: &[u64; 3],
    ) {
        // SAFETY: 调用方保证当前线程有效，故障发送只使用已安装并保活的能力。
        unsafe {
            (*thread).fault.label = Some(label);
            (*thread).fault.pc = pc;
            (*thread).fault.details = *details;
            self.send_fault(thread, label);
        }
    }

    /// 记录预算耗尽时的 SC badge 和已消耗时间，并投递超时故障。
    pub(crate) unsafe fn raise_timeout(
        &mut self,
        thread: *mut Tcb,
        endpoint: &RawCap,
        badge: u64,
        consumed_ns: TimeNs,
    ) {
        // SAFETY: 调度器保活线程及端点能力，并已请求重新调度。
        unsafe {
            (*thread).fault.label = Some(FaultLabel::Timeout);
            (*thread).fault.pc = (*thread).frame.user.pc;
            (*thread).fault.details = [badge, consumed_ns.value(), 0];
            self.send_ipc(thread, *endpoint, true, true, false);
        }
    }

    /// 按故障类型选择端点并发起故障 IPC。没有可调用的端点时停止故障线程。
    unsafe fn send_fault(&mut self, thread: *mut Tcb, label: FaultLabel) {
        // SAFETY: 内部端点能力已在能力派生链中保活。
        unsafe {
            let Some(cap) = (*thread).fault_endpoint(label) else {
                (*thread).state = ThreadState::Inactive;
                self.dequeue_ready(thread);
                return;
            };
            self.send_ipc(thread, *cap, true, true, label != FaultLabel::Timeout);
            self.sched.reschedule = true;
        }
    }

    /// 将故障记录编码为 IPC 消息，写入处理线程的接收现场。
    pub(crate) unsafe fn deliver_fault(
        sender: *mut Tcb,
        receiver: *mut Tcb,
        badge: u64,
        label: FaultLabel,
    ) {
        // SAFETY: 双方是不同的有效线程，接收长度受后备 IPC buffer 的可写性限制。
        unsafe {
            let pc = (*sender).fault.pc;
            let [first, second, third] = (*sender).fault.details;
            let frame = &mut (*receiver).frame;
            // 只有能力查找故障和未知系统调用可能用到 IPC buffer。
            let words = match label {
                FaultLabel::UserException => {
                    [pc, (*sender).frame.user.sp, (*sender).frame.user.spsr, first]
                },
                FaultLabel::Debug => [pc, first, second, third],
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

    /// 投递能力故障或未知系统调用故障。前四个消息字写入寄存器，
    /// 剩余消息字在接收方有可写 IPC buffer 时写入缓冲区。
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
                write((*sender).fault.pc);
                write((*sender).fault.address);
                write(u64::from((*sender).fault.receive));
                syscall::write_lookup_error(&(*sender).fault.lookup, write);
            } else {
                let frame = &(*sender).frame;
                for &word in &frame.user.x[..9] {
                    write(word);
                }
                write((*sender).fault.pc);
                write(frame.user.sp);
            }
            (*receiver).frame.user.x[1] = MessageInfo::new(label.value(), count as u64).value();
        }
    }

    /// 接受标签为零的故障回复，更新故障线程的现场并清除故障状态。
    pub(crate) unsafe fn reply_fault(sender: *mut Tcb, receiver: *mut Tcb, label: FaultLabel) {
        // SAFETY: receiver 正等待故障回复，发送长度和后备 Frame 已经过内核验证。
        unsafe {
            let info = MessageInfo::from((*sender).frame.user.x[1]);
            if info.label() != 0 {
                return;
            }
            (*receiver).frame.user.pc = (*receiver).fault.pc;
            if info.nr_mrs() != 0 {
                Self::write_fault_reply(sender, receiver, label);
            }
            (*receiver).sanitize_context();
            (*receiver).fault.label = None;
        }
    }

    /// 按故障类型把回复中允许修改的寄存器写回故障线程。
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
                    (*receiver)
                        .frame
                        .write_fault_prefix(count, |index| (*sender).message_word(index));
                },
                FaultLabel::Debug | FaultLabel::Vm if count != 0 => {
                    (*receiver).frame.user.pc = (*sender).message_word(0);
                },
                _ => {},
            }
        }
    }
}
