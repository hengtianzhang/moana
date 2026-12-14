// SPDX-License-Identifier: Apache-2.0
//! 故障投递与回复。故障现场留在原线程内，不创建完整寄存器快照。

use moa_time::TimeNs;
use moa_uapi::{FaultLabel, LookupError, MessageInfo};

use super::{KernelState, RawCap};
use crate::config::KernelConfig;
use crate::object::{Tcb, TcbSlot, ThreadState};
use crate::{arch, syscall};

#[derive(Debug)]
enum FaultPayload {
    None,
    Capability { address: u64, lookup: LookupError, receive: bool },
    Exception { label: FaultLabel, details: [u64; 3] },
}

/// 原线程保存的故障记录。不同故障的详情共用存储。
#[repr(C)]
#[derive(Debug)]
pub(crate) struct FaultState {
    pub(crate) pc: u64,
    payload: FaultPayload,
}

impl FaultState {
    pub(crate) const EMPTY: Self = Self { pc: 0, payload: FaultPayload::None };

    pub(crate) const fn capability(
        pc: u64,
        address: u64,
        receive: bool,
        lookup: LookupError,
    ) -> Self {
        Self { pc, payload: FaultPayload::Capability { address, lookup, receive } }
    }

    pub(crate) const fn exception(pc: u64, label: FaultLabel, details: &[u64; 3]) -> Self {
        Self { pc, payload: FaultPayload::Exception { label, details: *details } }
    }

    #[inline(always)]
    pub(crate) const fn label(&self) -> Option<FaultLabel> {
        match self.payload {
            FaultPayload::None => None,
            FaultPayload::Capability { .. } => Some(FaultLabel::Capability),
            FaultPayload::Exception { label, .. } => Some(label),
        }
    }

    #[inline(always)]
    pub(crate) const fn is_pending(&self) -> bool {
        !matches!(self.payload, FaultPayload::None)
    }

    pub(crate) const fn clear(&mut self) {
        self.payload = FaultPayload::None;
    }

    /// # Safety
    /// `state` 须指向对齐、已清零且由本核独占的存储。
    pub(crate) const unsafe fn init_zeroed(state: *mut Self) {
        // SAFETY: PC 已经清零，枚举通过原始指针初始化。
        unsafe { (&raw mut (*state).payload).write(FaultPayload::None) };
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
    pub(crate) unsafe fn capability_fault<C: KernelConfig>(
        &mut self,
        thread: *mut Tcb,
        address: u64,
        receive: bool,
        lookup: LookupError,
    ) {
        // SAFETY: thread 是当前有效线程，故障元数据由本核独占修改。
        unsafe {
            (*thread).fault =
                FaultState::capability((*thread).frame.syscall_pc(), address, receive, lookup);
            self.send_fault::<C>(thread, FaultLabel::Capability);
        }
    }

    /// 保存异常指令地址及详情，并投递用户态故障。
    ///
    /// # Safety
    ///
    /// 当前线程和全部内核对象必须有效且独占，现场须已保存。
    pub(crate) unsafe fn raise_exception<C: KernelConfig>(
        &mut self,
        thread: *mut Tcb,
        label: FaultLabel,
        pc: u64,
        details: &[u64; 3],
    ) {
        // SAFETY: 调用方保证当前线程有效，故障发送只使用已安装并保活的能力。
        unsafe {
            (*thread).fault = FaultState::exception(pc, label, details);
            self.send_fault::<C>(thread, label);
        }
    }

    /// 记录预算耗尽时的 SC badge 和已消耗时间，并投递超时故障。
    pub(crate) unsafe fn raise_timeout<C: KernelConfig>(
        &mut self,
        thread: *mut Tcb,
        endpoint: &RawCap,
        badge: u64,
        consumed_ns: TimeNs,
    ) {
        // SAFETY: 调度器保活线程及端点能力，并已请求重新调度。
        unsafe {
            (*thread).fault =
                FaultState::exception((*thread).frame.user.pc, FaultLabel::Timeout, &[
                    badge,
                    consumed_ns.value(),
                    0,
                ]);
            self.send_ipc::<C>(thread, *endpoint, true, true, false, None);
        }
    }

    /// 按故障类型选择端点并发起故障 IPC。没有可调用的端点时停止故障线程。
    unsafe fn send_fault<C: KernelConfig>(&mut self, thread: *mut Tcb, label: FaultLabel) {
        // SAFETY: 内部端点能力已在能力派生链中保活。
        unsafe {
            let Some(cap) = (*thread).fault_endpoint(label) else {
                (*thread).state = ThreadState::Inactive;
                self.dequeue_ready(thread);
                return;
            };
            self.send_ipc::<C>(thread, *cap, true, true, label != FaultLabel::Timeout, None);
            self.sched.reschedule = true;
        }
    }

    /// 将故障记录编码为 IPC 消息，写入处理线程的接收现场。
    pub(crate) unsafe fn deliver_fault(sender: *mut Tcb, receiver: *mut Tcb, badge: u64) {
        // SAFETY: 双方是不同的有效线程，后备 IPC buffer 由接收线程的能力保活。
        unsafe {
            let sender = &*sender;
            let receiver = &mut *receiver;
            let fault = &sender.fault;
            receiver.frame.user.x[0] = badge;
            let (label, count) = match &fault.payload {
                FaultPayload::Capability { address, lookup, receive } => {
                    let mut count = 4;
                    receiver.frame.user.x[2..5].copy_from_slice(&[
                        fault.pc,
                        *address,
                        u64::from(*receive),
                    ]);
                    syscall::write_lookup_error(lookup, |code, details| {
                        receiver.frame.user.x[5] = code;
                        if !details.is_empty() {
                            let buffer = receiver.ipc_buffer(true);
                            if !buffer.is_null() {
                                let message = &mut (*buffer).msg;
                                message[4..4 + details.len()].copy_from_slice(details);
                                count += details.len() as u64;
                            }
                        }
                    });
                    (FaultLabel::Capability, count)
                },
                FaultPayload::Exception { label, details } => {
                    (*label, Self::deliver_exception(sender, receiver, *label, details))
                },
                FaultPayload::None => unreachable!(),
            };
            receiver.frame.user.x[1] = MessageInfo::new(label.value(), count).value();
        }
    }

    /// 投递异常消息，并返回实际送达的消息字数。
    #[inline]
    unsafe fn deliver_exception(
        sender: &Tcb,
        receiver: &mut Tcb,
        label: FaultLabel,
        details: &[u64; 3],
    ) -> u64 {
        let pc = sender.fault.pc;
        let source = &sender.frame.user;
        let &[first, second, third] = details;
        let words = match label {
            FaultLabel::UserException => [pc, source.sp, source.spsr, first],
            FaultLabel::Debug => [pc, first, second, third],
            FaultLabel::Vm => [pc, first, second, u64::from(third != 0)],
            FaultLabel::Timeout => {
                receiver.frame.user.x[2..4].copy_from_slice(&[first, second]);
                return 2;
            },
            FaultLabel::UnknownSyscall => {
                receiver.frame.user.x[2..6].copy_from_slice(&source.x[..4]);
                let buffer = receiver.ipc_buffer(true);
                if buffer.is_null() {
                    return 4;
                }
                // SAFETY: 接收者持有可写 buffer，MR4–MR10 均在消息数组内。
                unsafe {
                    let message = &mut (*buffer).msg;
                    message[4..9].copy_from_slice(&source.x[4..9]);
                    message[9] = pc;
                    message[10] = source.sp;
                }
                return 11;
            },
            FaultLabel::Capability => unreachable!(),
        };
        receiver.frame.user.x[2..6].copy_from_slice(&words);
        4
    }

    /// 接受标签为零的故障回复，更新故障线程的现场并清除故障状态。
    pub(crate) unsafe fn reply_fault(
        sender: *mut Tcb,
        receiver: *mut Tcb,
        label: FaultLabel,
    ) -> bool {
        // SAFETY: 双方是不同的有效线程，接收者正等待故障回复。
        unsafe {
            let sender = &*sender;
            let receiver = &mut *receiver;
            let info = MessageInfo::from(sender.frame.user.x[1]);
            if info.label() != 0 {
                return false;
            }
            receiver.frame.user.pc = receiver.fault.pc;
            let requested = arch::word_to_usize(info.nr_mrs());
            if requested != 0 {
                Self::write_fault_reply(sender, receiver, label, requested);
            }
            receiver.sanitize_context();
            receiver.fault.clear();
            true
        }
    }

    /// 按故障类型裁剪回复，只在使用 MR4 之后的消息字时读取 IPC buffer。
    unsafe fn write_fault_reply(
        sender: &Tcb,
        receiver: &mut Tcb,
        label: FaultLabel,
        requested: usize,
    ) {
        let registers = &sender.frame.user.x;
        let target = &mut receiver.frame;
        match label {
            FaultLabel::Capability => {},
            FaultLabel::Debug | FaultLabel::Vm => target.user.pc = registers[2],
            FaultLabel::UserException => {
                target.write_fault_prefix(&registers[2..2 + requested.min(3)], &[]);
            },
            FaultLabel::UnknownSyscall | FaultLabel::Timeout => {
                let limit = if label == FaultLabel::UnknownSyscall { 11 } else { 36 };
                let count = requested.min(limit);
                let head = &registers[2..2 + count.min(4)];
                let mut tail = &[][..];
                if count > 4 {
                    let buffer = sender.ipc_buffer(false);
                    if !buffer.is_null() {
                        // SAFETY: 发送者持有可读 buffer，count 已限制在对应协议的范围内。
                        tail = unsafe { &(&(*buffer).msg)[4..count] };
                    }
                }
                if label == FaultLabel::UnknownSyscall {
                    target.user.x[..head.len()].copy_from_slice(head);
                    let (gprs, rest) = tail.split_at(tail.len().min(5));
                    target.user.x[4..4 + gprs.len()].copy_from_slice(gprs);
                    if let Some(&pc) = rest.first() {
                        target.user.pc = pc;
                    }
                    if let Some(&sp) = rest.get(1) {
                        target.user.sp = sp;
                    }
                } else {
                    target.write_fault_prefix(head, tail);
                }
            },
        }
    }
}
