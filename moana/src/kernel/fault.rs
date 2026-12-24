// SPDX-License-Identifier: Apache-2.0
//! Fault delivery and reply. The fault context remains in the original thread. A complete register
//! snapshot is not taken.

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

/// Fault records saved by the original thread. Details for different faults share the same storage.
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
    ///
    /// `state` must point to aligned, zeroed, and exclusively owned storage by this core.
    pub(crate) const unsafe fn init_zeroed(state: *mut Self) {
        // SAFETY: PC has been zeroed. Enumeration is initialized via raw pointer.
        unsafe { (&raw mut (*state).payload).write(FaultPayload::None) };
    }
}

impl Tcb {
    /// Timeout checks only dedicated endpoints. When the debug endpoint is unavailable, check
    /// general fault endpoints.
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
    /// Log the failed capability address and specific reason, and deliver a capability fault.
    pub(crate) unsafe fn capability_fault<C: KernelConfig>(
        &mut self,
        thread: *mut Tcb,
        address: u64,
        receive: bool,
        lookup: LookupError,
    ) {
        // SAFETY: Thread is the current effective thread. Fault metadata is
        // exclusively modified by this core.
        unsafe {
            (*thread).fault =
                FaultState::capability((*thread).frame.syscall_pc(), address, receive, lookup);
            self.send_fault::<C>(thread, FaultLabel::Capability);
        }
    }

    /// Save the exception instruction address and details, and deliver the fault to user space.
    ///
    /// # Safety
    ///
    /// The current thread and all kernel objects must be valid and exclusively held, and the
    /// context must have been saved.
    pub(crate) unsafe fn raise_exception<C: KernelConfig>(
        &mut self,
        thread: *mut Tcb,
        label: FaultLabel,
        pc: u64,
        details: &[u64; 3],
    ) {
        // SAFETY: The caller guarantees a valid current thread. Fault delivery uses only installed
        // capabilities that remain live.
        unsafe {
            (*thread).fault = FaultState::exception(pc, label, details);
            self.send_fault::<C>(thread, label);
        }
    }

    /// Log the SC badge when budget is exhausted and the elapsed time,
    /// then deliver a timeout fault.
    pub(crate) unsafe fn raise_timeout<C: KernelConfig>(
        &mut self,
        thread: *mut Tcb,
        endpoint: &RawCap,
        badge: u64,
        consumed_ns: TimeNs,
    ) {
        // SAFETY: The scheduler keeps the thread and endpoint capability alive and
        // has requested rescheduling.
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

    /// Select endpoint based on fault type and initiate fault IPC. Terminate the fault thread if no
    /// callable endpoint is available.
    unsafe fn send_fault<C: KernelConfig>(&mut self, thread: *mut Tcb, label: FaultLabel) {
        // SAFETY: The derivation chain keeps the internal endpoint capability alive.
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

    /// Encode the fault record as an IPC message and write it to the reception context of the
    /// processing thread.
    pub(crate) unsafe fn deliver_fault(sender: *mut Tcb, receiver: *mut Tcb, badge: u64) {
        // SAFETY: The threads are valid and distinct. The receiver's capability keeps the backing
        // IPC buffer alive.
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

    /// Deliver the exception message and return the number of words actually delivered.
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
                // SAFETY: The receiver holds a writable buffer. MR4–MR10 are all
                // within the message array.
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

    /// Accept fault reply with tag zero, update the fault thread's context,
    /// and clear the fault state.
    pub(crate) unsafe fn reply_fault(
        sender: *mut Tcb,
        receiver: *mut Tcb,
        label: FaultLabel,
    ) -> bool {
        // SAFETY: Both threads are valid and distinct. The receiver is waiting for a fault reply.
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

    /// Limit the reply to the fields for this fault type. Read the IPC buffer
    /// only for MR4 and later words.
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
                        // SAFETY: The sender holds a readable buffer, and count is constrained
                        // within the range specified by the protocol.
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
