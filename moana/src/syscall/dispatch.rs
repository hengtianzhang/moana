// SPDX-License-Identifier: Apache-2.0
//! 系统调用慢路径；只在需要时读取消息字。

use core::ptr;

use moa_time::Tick;
use moa_uapi::{
    CAP_ADDRESS_BITS, CapRights, ErrorCode, FaultLabel, LookupError, MessageInfo, Syscall,
};

use super::{Invocation, InvocationError, Result};
use crate::arch;
use crate::config::KernelConfig;
use crate::kernel::{
    CSpaceLookup, CapabilityKind, CapabilitySlot, ExtraCaps, KernelState, RawCap,
    resolve_slot_at_depth,
};
use crate::object::{
    EndpointCap, IpiSignalCap, IrqHandlerCap, NotificationCap, ReplyCap, Tcb, TcbSlot, ThreadState,
    VSpaceCap,
};

/// 当前系统调用的抢占、返回方式和对象调用回复。
#[derive(Debug)]
#[repr(C, align(16))]
pub(crate) struct SyscallState {
    pub(crate) operation_steps: usize,
    pub(crate) preempted: bool,
    pub(crate) restore_registers: bool,
    pub(crate) result: [u64; 5],
    pub(crate) result_len: usize,
}

impl SyscallState {
    pub(crate) const fn new() -> Self {
        Self {
            operation_steps: 0,
            preempted: false,
            restore_registers: true,
            result: [0; 5],
            result_len: 0,
        }
    }
}

impl KernelState {
    /// 处理已经保存现场的系统调用，调度出口由目标入口用最新时间完成。
    ///
    /// # Safety
    ///
    /// 当前线程、能力图和调度链接必须有效且由本核独占；now 为单调硬件时间。
    pub(crate) unsafe fn handle_syscall<C: KernelConfig>(&mut self, current: *mut Tcb, now: Tick) {
        // SAFETY: 入口保证完整现场和全部内核对象有效，参数在各操作提交前验证。
        unsafe {
            let Some(thread) = self.begin_syscall::<C>(current, now) else { return };
            let Some(syscall) = Syscall::try_from((*thread).frame.user.x[8]) else {
                self.raise_exception(
                    current,
                    FaultLabel::UnknownSyscall,
                    (*thread).frame.user.pc.wrapping_sub(4),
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
                    if let Ok(slot) = resolve_slot_at_depth(
                        (*thread).cap(TcbSlot::CSpace),
                        reply_address,
                        CAP_ADDRESS_BITS,
                        false,
                        true,
                    ) && let Some(cap) = ReplyCap::checked_from(&(*slot).cap)
                    {
                        self.send_reply(thread, cap.reply(), cap.rights(), None);
                    }
                    self.invoke_receive(thread, source, true, true);
                },
                Syscall::TrySendRecv | Syscall::TrySendRecvCall => {
                    self.invoke_send::<C>(thread, (*thread).frame.user.x[7], syscall);
                    if !self.syscall.preempted {
                        self.invoke_receive(
                            thread,
                            source,
                            true,
                            syscall == Syscall::TrySendRecvCall,
                        );
                    }
                },
                Syscall::Recv | Syscall::TryRecv | Syscall::RecvCall | Syscall::TryRecvCall => {
                    self.invoke_receive(
                        thread,
                        source,
                        matches!(syscall, Syscall::Recv | Syscall::RecvCall),
                        matches!(syscall, Syscall::RecvCall | Syscall::TryRecvCall),
                    );
                },
                Syscall::YieldBudget => self.yield_budget(thread),
            }
            self.restart_if_preempted(thread);
        }
    }

    /// 入口已解析发送或调用的目标槽。记账和超时投递仍先于对象操作。
    #[inline(always)]
    pub(crate) unsafe fn handle_invocation<C: KernelConfig>(
        &mut self,
        current: *mut Tcb,
        slot: *mut CapabilitySlot,
        op: Syscall,
        now: Tick,
    ) {
        // SAFETY: 本核独占当前线程，未超时时原 CSpace 的槽保持有效。
        unsafe {
            if let Some(thread) = self.begin_syscall::<C>(current, now) {
                let cap = &(*slot).cap;
                if op == Syscall::Send
                    && cap.is_kind(CapabilityKind::Endpoint)
                    && cap.rights().contains(CapRights::WRITE)
                    && MessageInfo::from((*thread).frame.user.x[1]).extra_caps() == 0
                {
                    self.send_ipc(thread, *cap, true, false, false, None);
                } else {
                    self.invoke_slot::<C>(thread, slot, op);
                }
                self.restart_if_preempted(thread);
            }
        }
    }

    #[inline]
    unsafe fn begin_syscall<C: KernelConfig>(
        &mut self,
        current: *mut Tcb,
        now: Tick,
    ) -> Option<*mut Tcb> {
        unsafe {
            self.syscall.restore_registers = false;
            // EL0 入口的当前线程可运行，只有用尽预算才会在此处改变它的运行状态。
            if self.account::<C>(current, now) {
                if (*current).state != ThreadState::Runnable {
                    if (*current).fault.label() == Some(FaultLabel::Timeout) {
                        (*current).fault.pc = (*current).frame.user.pc.wrapping_sub(4);
                    }
                    return None;
                }
                let sc = (*current).sc;
                if !sc.is_null() && !(*sc).refills.ready(now) {
                    self.syscall.restore_registers = true;
                    (*current).frame.user.pc = (*current).frame.fault_ip();
                    return None;
                }
            }
            self.syscall.operation_steps = 0;
            self.syscall.preempted = false;
            Some(current)
        }
    }

    #[inline]
    unsafe fn restart_if_preempted(&mut self, thread: *mut Tcb) {
        unsafe {
            if self.syscall.preempted && (*thread).state == ThreadState::Runnable {
                self.syscall.restore_registers = true;
                (*thread).frame.user.pc = (*thread).frame.fault_ip();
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
        // SAFETY: thread 为入口当前线程，CSpace 和消息缓冲区由已安装能力保活。
        unsafe {
            let cspace = CSpaceLookup::new((*thread).cap(TcbSlot::CSpace));
            let slot = match cspace.resolve_cptr(address, false) {
                Ok(slot) => slot,
                Err(error) => {
                    if matches!(syscall, Syscall::Send | Syscall::Call) {
                        self.capability_fault(thread, address, false, error);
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
        let call = syscall == Syscall::Call;
        let blocking = matches!(syscall, Syscall::Send | Syscall::Call);
        let combined = matches!(syscall, Syscall::TrySendRecv | Syscall::TrySendRecvCall);
        // SAFETY: 调用方已验证目标槽，所引用的对象在调用期间保活。
        unsafe {
            let cap = &(*slot).cap;
            let kind = cap.kind();
            if kind == Some(CapabilityKind::Notification) && cap.rights().contains(CapRights::WRITE)
            {
                let cap = NotificationCap::unchecked_from(cap);
                self.send_signal(cap.notification(), cap.badge());
                return;
            }
            if kind == Some(CapabilityKind::IpiSignal) {
                let signal = IpiSignalCap::unchecked_from(cap);
                if signal.is_configured() {
                    signal.signal::<C>();
                    return;
                }
            }
            if cap.can_call_endpoint() || kind == Some(CapabilityKind::Reply) {
                let count = MessageInfo::from((*thread).frame.user.x[1]).extra_caps();
                if count == 0 {
                    self.dispatch_ipc(thread, cap, syscall, None);
                } else {
                    self.invoke_ipc_with_caps(thread, cap, syscall, arch::word_to_usize(count));
                }
                return;
            }
            if combined
                && matches!(
                    kind,
                    Some(
                        CapabilityKind::Tcb
                            | CapabilityKind::FpContext
                            | CapabilityKind::DebugContext
                            | CapabilityKind::CNode
                            | CapabilityKind::DomainControl
                            | CapabilityKind::SchedControl
                            | CapabilityKind::SchedContext
                    )
                )
            {
                return;
            }
            let invocation = match Invocation::decode(thread, slot) {
                Ok(request) => request,
                Err((address, error)) => {
                    if blocking {
                        self.capability_fault(thread, address, false, error);
                    }
                    return;
                },
            };
            self.syscall.result_len = 0;
            let result = match kind {
                Some(CapabilityKind::Untyped) => self.invoke_untyped::<C>(&invocation),
                Some(CapabilityKind::FpContext) => self.invoke_fp_context(&invocation, call),
                Some(CapabilityKind::DebugContext) => self.invoke_debug(&invocation),
                Some(CapabilityKind::CNode) => self.invoke_cnode::<C>(&invocation),
                Some(CapabilityKind::Tcb) => self.invoke_tcb::<C>(&invocation, call),
                Some(CapabilityKind::SchedContext) => self.invoke_sched_context::<C>(&invocation),
                Some(CapabilityKind::SchedControl) => self.invoke_sched_control::<C>(&invocation),
                Some(CapabilityKind::DomainControl) => self.invoke_domain_control::<C>(&invocation),
                Some(CapabilityKind::Frame) => self.invoke_frame::<C>(&invocation),
                Some(CapabilityKind::VSpace) => {
                    self.invoke_vspace::<C>(&invocation, VSpaceCap::unchecked_from(cap))
                },
                Some(CapabilityKind::PageTable) => self.invoke_page_table(&invocation),
                Some(CapabilityKind::AsidControl) => self.invoke_asid_control::<C>(&invocation),
                Some(CapabilityKind::AsidPool) => self.invoke_asid_pool::<C>(&invocation),
                Some(CapabilityKind::IrqControl) => self.invoke_irq_control::<C>(&invocation),
                Some(CapabilityKind::IrqHandler) => {
                    self.invoke_irq_handler::<C>(&invocation, IrqHandlerCap::unchecked_from(cap))
                },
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

    #[inline(never)]
    unsafe fn invoke_ipc_with_caps(
        &mut self,
        thread: *mut Tcb,
        cap: &RawCap,
        syscall: Syscall,
        count: usize,
    ) {
        // SAFETY: 所有目标均已验证，count 取自消息头。
        unsafe {
            let buffer = (*thread).ipc_buffer(false);
            if buffer.is_null() {
                self.dispatch_ipc(thread, cap, syscall, None);
                return;
            }
            let mut extra = ExtraCaps::default();
            if let Err((address, error)) =
                Invocation::resolve_caps(thread, buffer, &mut extra[..count])
            {
                if matches!(syscall, Syscall::Send | Syscall::Call) {
                    self.capability_fault(thread, address, false, error);
                }
                return;
            }
            self.dispatch_ipc(thread, cap, syscall, Some(&extra));
        }
    }

    #[inline]
    unsafe fn dispatch_ipc(
        &mut self,
        thread: *mut Tcb,
        cap: &RawCap,
        syscall: Syscall,
        extra: Option<&ExtraCaps>,
    ) {
        // SAFETY: cap 是已验证的 Reply 或可发送 Endpoint，附带槽只供即时交付使用。
        unsafe {
            if let Some(reply) = ReplyCap::checked_from(cap) {
                self.send_reply(thread, reply.reply(), reply.rights(), extra);
            } else {
                let call = syscall == Syscall::Call;
                let blocking = matches!(syscall, Syscall::Send | Syscall::Call);
                let donate =
                    call || matches!(syscall, Syscall::TrySendRecv | Syscall::TrySendRecvCall);
                self.send_ipc(thread, *cap, blocking, call, donate, extra);
            }
        }
    }

    #[inline]
    unsafe fn invocation_reply(&self, thread: *mut Tcb, result: &Result<()>) {
        // 空回复和单字回复只涉及调用者寄存器。
        if result.is_ok() && self.syscall.result_len <= 1 {
            // SAFETY: 分发入口保活调用线程，只有有效消息字才覆盖相应寄存器。
            unsafe {
                let frame = &mut (*thread).frame;
                frame.user.x[0] = 0;
                frame.user.x[1] = MessageInfo::new(0, self.syscall.result_len as u64).value();
                if self.syscall.result_len != 0 {
                    frame.user.x[2] = self.syscall.result[0];
                }
            }
            return;
        }
        // SAFETY: 长回复与错误回复遵循同一接收现场和能力有效性要求。
        unsafe { self.reply_with_payload(thread, result) }
    }

    #[inline(never)]
    unsafe fn reply_with_payload(&self, thread: *mut Tcb, result: &Result<()>) {
        // SAFETY: 已确认调用者可接收回复，读取的目标现场由本次调用持有的能力保活。
        unsafe {
            match result {
                Err(error) => {
                    let mut count = 0;
                    error.encode(|word| {
                        if count < 4 || !(*thread).ipc_buffer(true).is_null() {
                            (*thread).write_message_word(count, word);
                            count += 1;
                        }
                    });
                    (*thread).frame.user.x[0] = 0;
                    (*thread).frame.user.x[1] =
                        MessageInfo::new(error.code().value(), count as u64).value();
                },
                Ok(()) if self.syscall.result_len == self.syscall.result.len() => {
                    Self::write_five_word_reply(thread, &self.syscall.result);
                },
                Ok(()) => Self::write_reply(
                    thread,
                    ErrorCode::NoError,
                    &self.syscall.result[..self.syscall.result_len],
                ),
            }
        }
    }

    unsafe fn write_five_word_reply(thread: *mut Tcb, words: &[u64; 5]) {
        // SAFETY: 调用者的现场和缓冲区由本核独占。没有缓冲区时只交付寄存器消息字。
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

    unsafe fn write_reply(thread: *mut Tcb, label: ErrorCode, words: &[u64]) {
        // SAFETY: 调用者仍在运行，回复来源由能力保活，与接收现场分离。
        unsafe {
            let length = words.len();
            let head = length.min(4);
            let (prefix, tail) = words.split_at(head);
            let frame = &mut (*thread).frame;
            for (dest, &word) in frame.user.x[2..6].iter_mut().zip(prefix) {
                *dest = word;
            }
            let mut delivered = head;
            if !tail.is_empty() {
                let buffer = (*thread).ipc_buffer(true);
                if !buffer.is_null() {
                    let dest = (&raw mut (*buffer).msg).cast::<u64>().add(4);
                    ptr::copy_nonoverlapping(tail.as_ptr(), dest, tail.len());
                    delivered = length;
                }
            }
            (*thread).frame.user.x[0] = 0;
            (*thread).frame.user.x[1] = MessageInfo::new(label.value(), delivered as u64).value();
        }
    }

    unsafe fn invoke_receive(
        &mut self,
        thread: *mut Tcb,
        address: u64,
        blocking: bool,
        with_reply: bool,
    ) {
        // SAFETY: thread 和 CSpace 有效；失败在修改接收队列前转为能力故障。
        unsafe {
            let Some(slot) = self.receive_slot(thread, address) else {
                return;
            };
            let cap = &(*slot).cap;
            if !cap.rights().contains(CapRights::READ) {
                self.receive_invalid(thread, address);
                return;
            }
            match cap.kind() {
                Some(CapabilityKind::Endpoint) => {
                    let reply = if with_reply {
                        let address = (*thread).frame.user.x[6];
                        let Some(slot) = self.receive_slot(thread, address) else {
                            return;
                        };
                        let Some(cap) = ReplyCap::checked_from(&(*slot).cap) else {
                            self.receive_invalid(thread, address);
                            return;
                        };
                        cap.reply()
                    } else {
                        ptr::null_mut()
                    };
                    self.receive_ipc(
                        thread,
                        EndpointCap::unchecked_from(cap).endpoint(),
                        blocking,
                        reply,
                    );
                },
                Some(CapabilityKind::Notification) => {
                    let notification = NotificationCap::unchecked_from(cap).notification();
                    if !(*notification).bound.is_null() && (*notification).bound != thread {
                        self.receive_invalid(thread, address);
                        return;
                    }
                    self.receive_signal(thread, notification, blocking);
                },
                _ => self.receive_invalid(thread, address),
            }
        }
    }

    unsafe fn receive_slot(
        &mut self,
        thread: *mut Tcb,
        address: u64,
    ) -> Option<*mut CapabilitySlot> {
        // SAFETY: thread 持有有效 CSpace，失败通过自身故障能力处理。
        unsafe {
            let cspace = CSpaceLookup::new((*thread).cap(TcbSlot::CSpace));
            match cspace.resolve_cptr(address, false) {
                Ok(slot) => Some(slot),
                Err(error) => {
                    self.capability_fault(thread, address, true, error);
                    None
                },
            }
        }
    }

    unsafe fn receive_invalid(&mut self, thread: *mut Tcb, address: u64) {
        // SAFETY: 同 receive_slot；类型和权限错误采用缺失能力故障布局。
        unsafe {
            self.capability_fault(thread, address, true, LookupError::MissingCapability {
                bits_left: 0,
            });
        }
    }

    /// 每 100 个工作单元检查一次真正的抢占条件，避免无事件重启长操作。
    pub(crate) fn preemption_point<C: KernelConfig>(&mut self, current: *mut Tcb) -> Result<()> {
        self.preemption_point_with(|kernel| kernel.check_preemption::<C>(current))
    }

    fn preemption_point_with(&mut self, check: impl FnOnce(&mut Self) -> Result<()>) -> Result<()> {
        const WORK_UNITS_PER_PREEMPTION: usize = 100;

        self.syscall.operation_steps += 1;
        if self.syscall.operation_steps < WORK_UNITS_PER_PREEMPTION {
            return Ok(());
        }
        self.syscall.operation_steps = 0;
        check(self)
    }

    /// 已完成一个可独立提交的工作段，检查硬件中断和预算是否需要立即交回调度器。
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

    use super::{CapabilityKind, CapabilitySlot, Tcb, ThreadState};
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
        // SAFETY: 电源能力没有后备对象，能力槽和线程在分发期间由本测试独占。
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
                assert_eq!(kernel.syscall.result_len, 1);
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

        // SAFETY: 测试独占线程现场，空 IPC buffer 槽只能交付寄存器消息字。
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
