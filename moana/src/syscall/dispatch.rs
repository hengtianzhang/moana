// SPDX-License-Identifier: Apache-2.0
//! System call slow path. Reads message words only when needed.

use core::ptr::NonNull;
use core::{hint, ptr};

use moa_time::Tick;
use moa_uapi::{
    CAP_ADDRESS_BITS, CapRights, ErrorCode, FaultLabel, LookupError, MessageInfo, Syscall,
};

use super::{Invocation, InvocationError, ReceiveTarget, ReplyReceiveTarget, Result, invalid_cap};
use crate::arch;
use crate::config::KernelConfig;
use crate::kernel::{
    CSpaceLookup, CapabilityKind, CapabilitySlot, ExtraCaps, KernelState, RawCap,
    ResolvedExtraCaps, resolve_slot_at_depth,
};
use crate::object::{
    AsidPoolCap, EndpointCap, IpiSignalCap, IrqHandlerCap, NotificationCap, Reply, ReplyCap, Tcb,
    TcbSlot, ThreadState, VSpaceCap,
};

#[derive(Debug, PartialEq, Eq)]
#[repr(u8)]
enum ReplyLength {
    Empty,
    Word,
    Five,
}

/// Current preemption, return mechanism, and object call reply behavior for the system call.
#[derive(Debug)]
#[repr(C, align(16))]
pub(crate) struct SyscallState {
    pub(crate) operation_steps: usize,
    pub(crate) preempted: bool,
    pub(crate) restore_registers: bool,
    result: [u64; 5],
    result_len: ReplyLength,
}

impl SyscallState {
    pub(crate) const fn new() -> Self {
        Self {
            operation_steps: 0,
            preempted: false,
            restore_registers: true,
            result: [0; 5],
            result_len: ReplyLength::Empty,
        }
    }

    pub(crate) const fn set_word_reply(&mut self, word: u64) {
        self.result[0] = word;
        self.result_len = ReplyLength::Word;
    }

    pub(crate) const fn five_word_reply(&mut self) -> &mut [u64; 5] {
        self.result_len = ReplyLength::Five;
        &mut self.result
    }
}

impl KernelState {
    /// Handle system calls after context preservation and decoding. Unknown calls
    /// are represented by `None`.
    ///
    /// # Safety
    ///
    /// The current thread, capability graph, and scheduling link must be valid and exclusively
    /// owned by this core. Now is monotonic hardware time.
    pub(crate) unsafe fn handle_syscall<C: KernelConfig>(
        &mut self,
        current: *mut Tcb,
        now: Tick,
        syscall: Option<Syscall>,
    ) {
        // SAFETY: Entry guarantees a complete context and valid access to all kernel objects.
        // Parameters are validated prior to each operation submission.
        unsafe {
            if !self.begin_syscall::<C>(current, now) {
                return;
            }
            let thread = current;
            let Some(syscall) = syscall else {
                self.raise_exception::<C>(
                    current,
                    FaultLabel::UnknownSyscall,
                    (*thread).frame.syscall_pc(),
                    &[0; 3],
                );
                return;
            };
            let source = (*thread).frame.user.x[0];
            match syscall {
                Syscall::Send | Syscall::TrySend | Syscall::Call => {
                    self.invoke_send::<C>(thread, source, syscall);
                },
                Syscall::ReplyRecvCall => {
                    let reply_address = (*thread).frame.user.x[6];
                    let mut reply = ptr::null_mut();
                    if let Ok(slot) = resolve_slot_at_depth::<C>(
                        (*thread).cap(TcbSlot::CSpace),
                        reply_address,
                        CAP_ADDRESS_BITS,
                        false,
                        true,
                    ) && let Some(cap) = ReplyCap::checked_from(&(*slot).cap)
                    {
                        let target = cap.reply::<C>();
                        // With capability, it may write to a shared CSpace. Upon reception, the
                        // latest layout must be consulted.
                        if MessageInfo::from((*thread).frame.user.x[1]).extra_caps() == 0 {
                            reply = target;
                        }
                        self.send_reply::<C>(thread, target, cap.rights(), None);
                    }
                    self.invoke_receive::<C>(thread, source, true, true, reply);
                },
                Syscall::TrySendRecv | Syscall::TrySendRecvCall => {
                    self.invoke_send::<C>(thread, (*thread).frame.user.x[7], syscall);
                    if !self.syscall.preempted {
                        self.invoke_receive::<C>(
                            thread,
                            source,
                            true,
                            syscall == Syscall::TrySendRecvCall,
                            ptr::null_mut(),
                        );
                    }
                },
                Syscall::Recv | Syscall::TryRecv | Syscall::RecvCall | Syscall::TryRecvCall => {
                    self.invoke_receive::<C>(
                        thread,
                        source,
                        matches!(syscall, Syscall::Recv | Syscall::RecvCall),
                        matches!(syscall, Syscall::RecvCall | Syscall::TryRecvCall),
                        ptr::null_mut(),
                    );
                },
                Syscall::YieldBudget => self.yield_budget(thread),
            }
            self.restart_if_preempted(thread);
        }
    }

    /// Entry has been parsed for the target slot to be sent or invoked. Accounting and timeout
    /// delivery still precede object operations.
    #[inline(always)]
    pub(crate) unsafe fn handle_invocation<C: KernelConfig>(
        &mut self,
        current: *mut Tcb,
        slot: *mut CapabilitySlot,
        op: Syscall,
        now: Tick,
    ) {
        // SAFETY: This core exclusively holds the current thread. Until timeout, the slot in the
        // original CSpace remains valid.
        unsafe {
            if self.begin_syscall::<C>(current, now) {
                let thread = current;
                let cap = &(*slot).cap;
                if op == Syscall::Send
                    && cap.is_kind(CapabilityKind::Endpoint)
                    && cap.rights().contains(CapRights::WRITE)
                    && MessageInfo::from((*thread).frame.user.x[1]).extra_caps() == 0
                {
                    self.send_ipc::<C>(thread, *cap, true, false, false, None);
                } else {
                    self.invoke_slot::<C>(thread, slot, op);
                }
                self.restart_if_preempted(thread);
            }
        }
    }

    /// Continue receiving for objects using entry parsing. Generate a complete
    /// capability fault on lookup failure.
    pub(crate) unsafe fn handle_receive<C: KernelConfig>(
        &mut self,
        thread: *mut Tcb,
        target: &ReceiveTarget,
        syscall: Syscall,
        now: Tick,
    ) {
        // SAFETY: The entry path keeps the thread and receiver object alive. Both remain valid if
        // accounting permits execution to continue.
        unsafe {
            if self.begin_syscall::<C>(thread, now) {
                let blocking = matches!(syscall, Syscall::Recv | Syscall::RecvCall);
                match *target {
                    ReceiveTarget::LookupFailed(address) => {
                        // This accounting entry did not modify the CSpace. It only rechecked failed
                        // addresses to obtain fault details.
                        self.receive_slot::<C>(thread, address);
                    },
                    ReceiveTarget::Invalid(address) => self.receive_invalid::<C>(thread, address),
                    ReceiveTarget::Endpoint { endpoint, reply } => {
                        self.receive_ipc::<C>(thread, endpoint, blocking, reply);
                    },
                    ReceiveTarget::Notification(notification) => {
                        self.receive_signal(thread, notification, blocking);
                    },
                }
                self.restart_if_preempted(thread);
            }
        }
    }

    /// Continue without attaching any capability in the reply and reception, reusing the
    /// entry-validated object.
    pub(crate) unsafe fn handle_reply_receive<C: KernelConfig>(
        &mut self,
        thread: *mut Tcb,
        target: &ReplyReceiveTarget,
        now: Tick,
    ) {
        // SAFETY: Accounting allows previously parsed objects to remain valid when continuation is
        // permitted. Replies without attached capability do not modify CSpace.
        unsafe {
            if self.begin_syscall::<C>(thread, now) {
                self.send_reply::<C>(thread, target.reply, target.rights, None);
                self.receive_ipc::<C>(thread, target.endpoint, true, target.reply);
                self.restart_if_preempted(thread);
            }
        }
    }

    #[inline]
    unsafe fn begin_syscall<C: KernelConfig>(&mut self, current: *mut Tcb, now: Tick) -> bool {
        unsafe {
            self.syscall.restore_registers = false;
            // The current thread running in EL0 can proceed, and its execution state will only be
            // changed if the budget is exhausted.
            if self.account::<C>(current, now) {
                if (*current).state != ThreadState::Runnable {
                    if (*current).fault.label() == Some(FaultLabel::Timeout) {
                        (*current).fault.pc = (*current).frame.syscall_pc();
                    }
                    return false;
                }
                let sc = (*current).sc;
                if !sc.is_null() && !(*sc).refills.ready(now) {
                    self.syscall.restore_registers = true;
                    (*current).frame.user.pc = (*current).frame.syscall_pc();
                    return false;
                }
            }
            self.syscall.operation_steps = 0;
            self.syscall.preempted = false;
            true
        }
    }

    #[inline]
    unsafe fn restart_if_preempted(&mut self, thread: *mut Tcb) {
        unsafe {
            if self.syscall.preempted && (*thread).state == ThreadState::Runnable {
                self.syscall.restore_registers = true;
                (*thread).frame.user.pc = (*thread).frame.syscall_pc();
                self.sched.reschedule = true;
            }
        }
    }

    unsafe fn invoke_send<C: KernelConfig>(
        &mut self,
        thread: *mut Tcb,
        address: u64,
        syscall: Syscall,
    ) {
        // SAFETY: The thread is current on entry. Installed capabilities keep the CSpace and
        // message buffer alive.
        unsafe {
            let cspace = CSpaceLookup::<C>::new((*thread).cap(TcbSlot::CSpace));
            let slot = match cspace.resolve_cptr(address, false) {
                Ok(slot) => slot,
                Err(error) => {
                    (*thread).cache_progress.clear();
                    if matches!(syscall, Syscall::Send | Syscall::Call) {
                        self.capability_fault::<C>(thread, address, false, error);
                    }
                    return;
                },
            };
            self.invoke_slot::<C>(thread, slot, syscall);
        }
    }

    unsafe fn invoke_slot<C: KernelConfig>(
        &mut self,
        thread: *mut Tcb,
        slot: *mut CapabilitySlot,
        syscall: Syscall,
    ) {
        // SAFETY: The caller has located the service slot. The slot and target object
        // are valid during dispatch.
        unsafe {
            let cap = &(*slot).cap;
            let kind = cap.kind();
            if (*thread).cache_progress.pending() {
                hint::cold_path();
                let progress = &mut (*thread).cache_progress;
                if progress.is_restart(&(*thread).frame) {
                    if kind == Some(progress.kind()) {
                        self.invoke_object::<C>(thread, slot, syscall, kind);
                        if !self.syscall.preempted {
                            (*thread).cache_progress.clear();
                        }
                    } else {
                        progress.clear();
                        if syscall == Syscall::Call {
                            Self::write_error_reply(thread, &invalid_cap(0));
                        }
                    }
                    return;
                }
                progress.clear();
            }
            match kind {
                Some(CapabilityKind::Notification) if cap.rights().contains(CapRights::WRITE) => {
                    let cap = NotificationCap::unchecked_from(cap);
                    self.send_signal(cap.notification::<C>(), cap.badge());
                },
                Some(CapabilityKind::IpiSignal)
                    if IpiSignalCap::unchecked_from(cap).is_configured() =>
                {
                    IpiSignalCap::unchecked_from(cap).signal::<C>();
                },
                Some(CapabilityKind::Endpoint)
                    if cap.rights().contains(CapRights::WRITE)
                        && cap.rights().allows_reply_chain() =>
                {
                    self.invoke_ipc::<C>(thread, cap, syscall, false);
                },
                Some(CapabilityKind::Reply) => self.invoke_ipc::<C>(thread, cap, syscall, true),
                kind => self.invoke_object::<C>(thread, slot, syscall, kind),
            }
        }
    }

    // Object invokes separate allocation of requests and error details. IPC dispatch can directly
    // pass them to the corresponding handler function.
    #[inline(never)]
    unsafe fn invoke_object<C: KernelConfig>(
        &mut self,
        thread: *mut Tcb,
        slot: *mut CapabilitySlot,
        syscall: Syscall,
        kind: Option<CapabilityKind>,
    ) {
        let call = syscall == Syscall::Call;
        let blocking = matches!(syscall, Syscall::Send | Syscall::Call);
        let combined = matches!(syscall, Syscall::TrySendRecv | Syscall::TrySendRecvCall);
        // SAFETY: The caller keeps the service slot and type-checked object alive.
        unsafe {
            if combined
                && matches!(
                    kind,
                    Some(
                        CapabilityKind::Tcb
                            | CapabilityKind::FpContext
                            | CapabilityKind::DebugContext
                            | CapabilityKind::PmuContext
                            | CapabilityKind::PmuControl
                            | CapabilityKind::CNode
                            | CapabilityKind::DomainControl
                            | CapabilityKind::SchedControl
                            | CapabilityKind::SchedContext
                    )
                )
            {
                return;
            }
            let invocation = match Invocation::decode::<C>(thread, slot) {
                Ok(request) => request,
                Err((address, error)) => {
                    if blocking {
                        self.capability_fault::<C>(thread, address, false, error);
                    }
                    return;
                },
            };
            self.syscall.result_len = ReplyLength::Empty;
            let result = match kind {
                Some(CapabilityKind::Untyped) => self.invoke_untyped::<C>(&invocation),
                Some(CapabilityKind::FpContext) => self.invoke_fp_context::<C>(&invocation, call),
                Some(CapabilityKind::DebugContext) => self.invoke_debug::<C>(&invocation),
                Some(CapabilityKind::PmuControl) => self.invoke_pmu_control::<C>(&invocation),
                Some(CapabilityKind::PmuContext) => self.invoke_pmu::<C>(&invocation),
                Some(CapabilityKind::CNode) => self.invoke_cnode::<C>(&invocation),
                Some(CapabilityKind::Tcb) => self.invoke_tcb::<C>(&invocation, call),
                Some(CapabilityKind::SchedContext) => self.invoke_sched_context::<C>(&invocation),
                Some(CapabilityKind::SchedControl) => self.invoke_sched_control::<C>(&invocation),
                Some(CapabilityKind::DomainControl) => self.invoke_domain_control::<C>(&invocation),
                Some(CapabilityKind::Frame) => self.invoke_frame::<C>(&invocation),
                Some(CapabilityKind::VSpace) => {
                    self.invoke_vspace::<C>(&invocation, VSpaceCap::unchecked_from(&(*slot).cap))
                },
                Some(CapabilityKind::PageTable) => self.invoke_page_table::<C>(&invocation),
                Some(CapabilityKind::AsidControl) => self.invoke_asid_control::<C>(&invocation),
                Some(CapabilityKind::AsidPool) => self
                    .invoke_asid_pool::<C>(&invocation, AsidPoolCap::unchecked_from(&(*slot).cap)),
                Some(CapabilityKind::IrqControl) => self.invoke_irq_control::<C>(&invocation),
                Some(CapabilityKind::IrqHandler) => self.invoke_irq_handler::<C>(
                    &invocation,
                    IrqHandlerCap::unchecked_from(&(*slot).cap),
                ),
                Some(CapabilityKind::PowerControl) => self.invoke_power_control::<C>(&invocation),
                _ => Err(InvocationError::new(ErrorCode::IllegalOperation)),
            };
            if call
                && !self.syscall.preempted
                && (*thread).yield_to.is_null()
                && (*thread).state == ThreadState::Runnable
            {
                self.invocation_reply(thread, &result);
            }
        }
    }

    #[inline(always)]
    unsafe fn invoke_ipc<C: KernelConfig>(
        &mut self,
        thread: *mut Tcb,
        cap: &RawCap,
        syscall: Syscall,
        reply: bool,
    ) {
        // SAFETY: Distributor has verified capability type. Message header
        // originates from the current thread.
        unsafe {
            let count =
                arch::word_to_usize(MessageInfo::from((*thread).frame.user.x[1]).extra_caps());
            if count == 0 {
                self.dispatch_ipc::<C>(thread, cap, syscall, reply, None);
            } else {
                self.invoke_ipc_with_caps::<C>(thread, cap, syscall, reply, count);
            }
        }
    }

    #[inline(never)]
    unsafe fn invoke_ipc_with_caps<C: KernelConfig>(
        &mut self,
        thread: *mut Tcb,
        cap: &RawCap,
        syscall: Syscall,
        reply: bool,
        count: usize,
    ) {
        // SAFETY: All targets have been verified. Count is derived from the message header.
        unsafe {
            let Some(source) = NonNull::new((*thread).ipc_buffer(false)) else {
                self.dispatch_ipc::<C>(thread, cap, syscall, reply, None);
                return;
            };
            let mut extra = ResolvedExtraCaps { slots: ExtraCaps::default(), source };
            if let Err((address, error)) =
                Invocation::resolve_caps::<C>(thread, source.as_ptr(), &mut extra.slots[..count])
            {
                if matches!(syscall, Syscall::Send | Syscall::Call) {
                    self.capability_fault::<C>(thread, address, false, error);
                }
                return;
            }
            self.dispatch_ipc::<C>(thread, cap, syscall, reply, Some(&extra));
        }
    }

    #[inline]
    unsafe fn dispatch_ipc<C: KernelConfig>(
        &mut self,
        thread: *mut Tcb,
        cap: &RawCap,
        syscall: Syscall,
        reply: bool,
        extra: Option<&ResolvedExtraCaps>,
    ) {
        // SAFETY: Cap is a validated Reply or sendable Endpoint. The slot is intended solely for
        // immediate delivery.
        unsafe {
            if reply {
                let reply = ReplyCap::unchecked_from(cap);
                self.send_reply::<C>(thread, reply.reply::<C>(), reply.rights(), extra);
            } else {
                let call = syscall == Syscall::Call;
                let blocking = matches!(syscall, Syscall::Send | Syscall::Call);
                let donate =
                    call || matches!(syscall, Syscall::TrySendRecv | Syscall::TrySendRecvCall);
                self.send_ipc::<C>(thread, *cap, blocking, call, donate, extra);
            }
        }
    }

    #[inline]
    unsafe fn invocation_reply(&self, thread: *mut Tcb, result: &Result<()>) {
        // SAFETY: Both the caller and the reply value are owned by this core. Only the registers
        // actually delivered are overwritten.
        unsafe {
            if let Err(error) = result {
                Self::write_error_reply(thread, error);
                return;
            }
            let registers = &mut (*thread).frame.user.x;
            match self.syscall.result_len {
                ReplyLength::Empty => {
                    registers[0] = 0;
                    registers[1] = 0;
                },
                ReplyLength::Word => {
                    registers[0] = 0;
                    registers[1] = MessageInfo::new(0, 1).value();
                    registers[2] = self.syscall.result[0];
                },
                ReplyLength::Five => Self::write_five_word_reply(thread, &self.syscall.result),
            }
        }
    }

    #[inline(never)]
    unsafe fn write_error_reply(thread: *mut Tcb, error: &InvocationError) {
        // SAFETY: The caller keeps the thread and its backing capabilities alive. An error contains
        // at most five message words.
        unsafe {
            let mut count = 0;
            error.encode(|word| {
                if count < 4 {
                    (*thread).frame.user.x[count + 2] = word;
                    count += 1;
                } else if let Some(buffer) = (*thread).ipc_buffer(true).as_mut() {
                    buffer.set_mr(count, word);
                    count += 1;
                }
            });
            (*thread).frame.user.x[0] = 0;
            (*thread).frame.user.x[1] =
                MessageInfo::new(error.code().value(), count as u64).value();
        }
    }

    unsafe fn write_five_word_reply(thread: *mut Tcb, words: &[u64; 5]) {
        // SAFETY: The caller's context and buffer are exclusive to this core. When no buffer is
        // present, only the register message word is delivered.
        unsafe {
            let buffer = (*thread).ipc_buffer(true);
            let length = if buffer.is_null() {
                4
            } else {
                (*buffer).set_mr(4, words[4]);
                5
            };
            let frame = &mut (*thread).frame;
            frame.user.x[0] = 0;
            frame.user.x[1] = MessageInfo::new(0, length).value();
            frame.user.x[2..6].copy_from_slice(&words[..4]);
        }
    }

    unsafe fn invoke_receive<C: KernelConfig>(
        &mut self,
        thread: *mut Tcb,
        address: u64,
        blocking: bool,
        with_reply: bool,
        mut reply: *mut Reply,
    ) {
        // SAFETY: Thread and CSpace are valid. Failure occurs when converting to capability before
        // modifying the receive queue.
        unsafe {
            let slot = self.receive_slot::<C>(thread, address);
            if slot.is_null() {
                return;
            }
            let cap = &(*slot).cap;
            if !cap.rights().contains(CapRights::READ) {
                self.receive_invalid::<C>(thread, address);
                return;
            }
            match cap.kind() {
                Some(CapabilityKind::Endpoint) => {
                    if with_reply && reply.is_null() {
                        let address = (*thread).frame.user.x[6];
                        let slot = self.receive_slot::<C>(thread, address);
                        if slot.is_null() {
                            return;
                        }
                        let Some(cap) = ReplyCap::checked_from(&(*slot).cap) else {
                            self.receive_invalid::<C>(thread, address);
                            return;
                        };
                        reply = cap.reply::<C>();
                    }
                    self.receive_ipc::<C>(
                        thread,
                        EndpointCap::unchecked_from(cap).endpoint::<C>(),
                        blocking,
                        reply,
                    );
                },
                Some(CapabilityKind::Notification) => {
                    let notification = NotificationCap::unchecked_from(cap).notification::<C>();
                    if !(*notification).bound.is_null() && (*notification).bound != thread {
                        self.receive_invalid::<C>(thread, address);
                        return;
                    }
                    self.receive_signal(thread, notification, blocking);
                },
                _ => self.receive_invalid::<C>(thread, address),
            }
        }
    }

    unsafe fn receive_slot<C: KernelConfig>(
        &mut self,
        thread: *mut Tcb,
        address: u64,
    ) -> *mut CapabilitySlot {
        // SAFETY: The thread holds a valid CSpace. Failure is handled via
        // its own faulting capability.
        unsafe {
            let cspace = CSpaceLookup::<C>::new((*thread).cap(TcbSlot::CSpace));
            match cspace.resolve_cptr(address, false) {
                Ok(slot) => slot,
                Err(error) => {
                    self.capability_fault::<C>(thread, address, true, error);
                    ptr::null_mut()
                },
            }
        }
    }

    #[cold]
    #[inline(never)]
    unsafe fn receive_invalid<C: KernelConfig>(&mut self, thread: *mut Tcb, address: u64) {
        // SAFETY: Same as receive_slot. Type and permission errors use
        // missing capability fault layout.
        unsafe {
            self.capability_fault::<C>(thread, address, true, LookupError::MissingCapability {
                bits_left: 0,
            });
        }
    }

    /// Check true preemption conditions every 100 work units to avoid restarting long-running
    /// operations without events.
    pub(crate) fn preemption_point<C: KernelConfig>(&mut self, current: *mut Tcb) -> Result<()> {
        self.preemption_point_with(|kernel| kernel.check_preemption::<C>(current))
    }

    fn preemption_point_with(&mut self, check: impl FnOnce(&mut Self) -> Result<()>) -> Result<()> {
        const WORK_UNITS_PER_PREEMPTION: usize = 100;

        self.syscall.operation_steps += 1;
        if self.syscall.operation_steps < WORK_UNITS_PER_PREEMPTION {
            return Ok(());
        }
        hint::cold_path();
        self.syscall.operation_steps = 0;
        check(self)
    }

    /// A self-contained work segment has been completed, checking if a hardware interrupt or budget
    /// requires immediate return to the scheduler.
    pub(crate) fn check_preemption<C: KernelConfig>(&mut self, current: *mut Tcb) -> Result<()> {
        if !self.sched.reschedule && !arch::preemption_pending::<C>(self, current) {
            return Ok(());
        }
        self.syscall.preempted = true;
        Err(InvocationError::new(ErrorCode::NoError))
    }
}

#[cfg(test)]
mod tests {
    mod config {
        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/board.rs"));
    }

    use core::{ptr, slice};

    use config::TestBoard;
    use moa_boot::BootCpu;
    use moa_uapi::{CapRights, CpuState, MessageInfo, PhysAddr, PowerControlOp, Syscall};

    use super::{CapabilityKind, CapabilitySlot, ReplyLength, Tcb, ThreadState};
    use crate::kernel::{KernelState, RawCap};

    #[test]
    fn one_way_power_queries_execute_without_writing_a_reply() {
        const CPU: BootCpu = BootCpu { affinity: 0, resume: PhysAddr::from(0x1000) };
        let mut kernel = KernelState::test_storage();
        kernel.topology.cpus = slice::from_ref(&CPU);
        let mut thread = Tcb::new();
        thread.state = ThreadState::Runnable;
        thread.frame.user.x[1] = MessageInfo::new(PowerControlOp::CpuState.value(), 1).value();
        let saved = thread.frame;
        // SAFETY: Power capabilities have no backing object. This test has exclusive access to the
        // capability slot and thread during dispatch.
        unsafe {
            let mut slot = CapabilitySlot::new(RawCap::new_with_rights(
                CapabilityKind::PowerControl,
                CapRights::READ,
            ));
            for syscall in
                [Syscall::Send, Syscall::TrySend, Syscall::TrySendRecv, Syscall::TrySendRecvCall]
            {
                kernel.syscall.result[0] = u64::MAX;
                kernel.invoke_slot::<TestBoard>(&raw mut thread, &raw mut slot, syscall);
                assert_eq!(kernel.syscall.result_len, ReplyLength::Word);
                assert_eq!(kernel.syscall.result[0], CpuState::Online.value());
                assert_eq!(thread.frame, saved);
            }
        }
    }

    #[test]
    fn five_word_reply_without_ipc_buffer_delivers_four_register_words() {
        let mut thread = Tcb::new();
        thread.frame.user.x[6] = u64::MAX;
        let words = [11, 22, 33, 44, 55];

        // SAFETY: Test exclusive thread context. Empty IPC buffer slot can only
        // deliver register message words.
        unsafe { KernelState::write_five_word_reply(&raw mut thread, &words) };

        assert_eq!(thread.frame.user.x[0], 0);
        assert_eq!(thread.frame.user.x[1], MessageInfo::new(0, 4).value());
        assert_eq!(&thread.frame.user.x[2..6], &words[..4]);
        assert_eq!(thread.frame.user.x[6], u64::MAX);
    }

    #[test]
    fn preemption_is_checked_every_hundred_units_only_when_requested() {
        let mut kernel = KernelState::test_storage();
        kernel.sched.reschedule = true;
        for _ in 0..99 {
            assert!(kernel.preemption_point::<TestBoard>(ptr::null_mut()).is_ok());
        }
        assert!(kernel.preemption_point::<TestBoard>(ptr::null_mut()).is_err());
        assert!(kernel.syscall.preempted);
        assert_eq!(kernel.syscall.operation_steps, 0);

        kernel.syscall.preempted = false;
        kernel.sched.reschedule = false;
        for _ in 0..100 {
            assert!(kernel.preemption_point_with(|_| Ok(())).is_ok());
        }
        assert!(!kernel.syscall.preempted);
        assert_eq!(kernel.syscall.operation_steps, 0);
    }
}
