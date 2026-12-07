// SPDX-License-Identifier: Apache-2.0
//! 系统调用慢路径；只在需要时读取消息字。

use core::ptr;

use moa_uapi::{CapRights, ErrorCode, FaultLabel, LookupError, MessageInfo, Syscall};

use super::{Invocation, InvocationError};
use crate::config::KernelConfig;
use crate::kernel::{
    CapAddress, CapabilityKind, CapabilitySlot, KernelState, lookup_address, lookup_slot,
};
use crate::object::{IpiSignalCap, Notification, Reply, Tcb, TcbSlot, ThreadState};
use crate::{arch, kernel};

impl KernelState {
    /// 处理已经保存现场的系统调用，调度出口由目标入口用最新时间完成。
    ///
    /// # Safety
    ///
    /// 当前线程、能力图和调度链接必须有效且由本核独占；now 为单调硬件时间。
    pub(crate) unsafe fn handle_syscall<C: KernelConfig, const RAM_BASE: u64>(
        &mut self,
        current: *mut Tcb,
        now: u64,
    ) {
        // SAFETY: 入口保证完整现场和全部内核对象有效，参数在各操作提交前验证。
        unsafe {
            let Some(thread) = self.begin_syscall::<C, RAM_BASE>(current, now) else { return };
            let Some(syscall) = Syscall::try_from((*thread).frame.user.x[8]) else {
                self.raise_exception::<RAM_BASE>(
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
                    self.invoke_send::<C, RAM_BASE>(thread, source, syscall);
                },
                Syscall::ReplyRecvCall => {
                    let reply_address = (*thread).frame.user.x[6];
                    if let Ok(slot) =
                        lookup_slot((*thread).cap(TcbSlot::CSpace), reply_address, 64, false, true)
                        && (*slot).cap.is_kind(CapabilityKind::Reply)
                    {
                        let cap = &(*slot).cap;
                        self.send_reply::<RAM_BASE>(thread, CapAddress::pointer(cap), cap.rights());
                    }
                    self.invoke_receive::<RAM_BASE>(thread, source, true, true);
                },
                Syscall::TrySendRecv | Syscall::TrySendRecvCall => {
                    self.invoke_send::<C, RAM_BASE>(thread, (*thread).frame.user.x[7], syscall);
                    if !self.syscall.preempted {
                        self.invoke_receive::<RAM_BASE>(
                            thread,
                            source,
                            true,
                            syscall == Syscall::TrySendRecvCall,
                        );
                    }
                },
                Syscall::Recv | Syscall::TryRecv | Syscall::RecvCall | Syscall::TryRecvCall => {
                    self.invoke_receive::<RAM_BASE>(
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
    pub(crate) unsafe fn handle_invocation<C: KernelConfig, const RAM_BASE: u64>(
        &mut self,
        current: *mut Tcb,
        slot: *mut CapabilitySlot,
        op: Syscall,
        now: u64,
    ) {
        // SAFETY: 本核独占当前线程，未超时时原 CSpace 的槽保持有效。
        unsafe {
            if let Some(thread) = self.begin_syscall::<C, RAM_BASE>(current, now) {
                let cap = &(*slot).cap;
                if op == Syscall::Send
                    && cap.is_kind(CapabilityKind::Endpoint)
                    && cap.rights().contains(CapRights::WRITE)
                    && MessageInfo::from((*thread).frame.user.x[1]).extra_caps() == 0
                {
                    self.send_ipc::<RAM_BASE>(thread, *cap, true, false, false);
                } else {
                    self.invoke_slot::<C, RAM_BASE>(thread, slot, op);
                }
                self.restart_if_preempted(thread);
            }
        }
    }

    #[inline]
    unsafe fn begin_syscall<C: KernelConfig, const RAM_BASE: u64>(
        &mut self,
        current: *mut Tcb,
        now: u64,
    ) -> Option<*mut Tcb> {
        unsafe {
            self.syscall.restore_registers = false;
            // EL0 入口的当前线程可运行，只有用尽预算才会在此处改变它的运行状态。
            if self.account::<C, RAM_BASE>(current, now) {
                if (*current).state != ThreadState::Runnable {
                    if (*current).fault == FaultLabel::Timeout.value() {
                        (*current).fault_pc = (*current).frame.user.pc.wrapping_sub(4);
                    }
                    return None;
                }
                let sc = (*current).sc;
                if !sc.is_null() && !(*sc).ready(now) {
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

    unsafe fn invoke_send<C: KernelConfig, const RAM_BASE: u64>(
        &mut self,
        thread: *mut Tcb,
        address: u64,
        syscall: Syscall,
    ) {
        // SAFETY: thread 为入口当前线程，CSpace 和消息缓冲区由已安装能力保活。
        unsafe {
            let slot = match lookup_address((*thread).cap(TcbSlot::CSpace), address, false) {
                Ok(slot) => slot,
                Err(error) => {
                    if matches!(syscall, Syscall::Send | Syscall::Call) {
                        self.capability_fault::<RAM_BASE>(thread, address, false, error);
                    }
                    return;
                },
            };
            self.invoke_slot::<C, RAM_BASE>(thread, slot, syscall);
        }
    }

    unsafe fn invoke_slot<C: KernelConfig, const RAM_BASE: u64>(
        &mut self,
        thread: *mut Tcb,
        slot: *mut CapabilitySlot,
        syscall: Syscall,
    ) {
        let call = syscall == Syscall::Call;
        let blocking = matches!(syscall, Syscall::Send | Syscall::Call);
        let combined = matches!(syscall, Syscall::TrySendRecv | Syscall::TrySendRecvCall);
        let donate = call || combined;
        // SAFETY: 调用方已验证目标槽，所引用的对象在调用期间保活。
        unsafe {
            let cap = &(*slot).cap;
            let kind = cap.kind();
            if kind == Some(CapabilityKind::Notification) && cap.rights().contains(CapRights::WRITE)
            {
                self.send_signal(CapAddress::pointer::<Notification>(cap), cap.data());
                return;
            }
            if kind == Some(CapabilityKind::IpiSignal) {
                let signal = IpiSignalCap::from_raw_unchecked(cap);
                if signal.is_configured() {
                    #[cfg(all(
                        target_arch = "aarch64",
                        target_os = "none",
                        target_abi = "softfloat"
                    ))]
                    self.signal_ipi::<C>(signal);
                    return;
                }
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
                        self.capability_fault::<RAM_BASE>(thread, address, false, error);
                    }
                    return;
                },
            };
            self.syscall.result_len = 0;
            let result = match kind {
                Some(CapabilityKind::Endpoint) if cap.rights().contains(CapRights::WRITE) => {
                    self.send_ipc::<RAM_BASE>(thread, *cap, blocking, call, donate);
                    return;
                },
                Some(CapabilityKind::Reply) => {
                    self.send_reply::<RAM_BASE>(thread, CapAddress::pointer(cap), cap.rights());
                    return;
                },
                Some(CapabilityKind::Untyped) => self.invoke_untyped::<C, RAM_BASE>(&invocation),
                Some(CapabilityKind::FpContext) => self.invoke_fp_context(&invocation, call),
                Some(CapabilityKind::DebugContext) => self.invoke_debug(&invocation),
                Some(CapabilityKind::CNode) => self.invoke_cnode::<C, RAM_BASE>(&invocation),
                Some(CapabilityKind::Tcb) => self.invoke_tcb::<C, RAM_BASE>(&invocation, call),
                Some(
                    CapabilityKind::SchedContext
                    | CapabilityKind::SchedControl
                    | CapabilityKind::DomainControl,
                ) => self.invoke_sched::<C>(&invocation),
                Some(CapabilityKind::Frame) => self.invoke_frame::<C, RAM_BASE>(&invocation),
                Some(
                    CapabilityKind::VSpace
                    | CapabilityKind::PageTable
                    | CapabilityKind::AsidControl
                    | CapabilityKind::AsidPool,
                ) => self.invoke_vm::<C, RAM_BASE>(&invocation),
                Some(CapabilityKind::IrqControl | CapabilityKind::IrqHandler) => {
                    self.invoke_irq::<C, RAM_BASE>(&invocation)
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

    #[inline]
    unsafe fn invocation_reply(&self, thread: *mut Tcb, result: &Result<(), InvocationError>) {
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
    unsafe fn reply_with_payload(&self, thread: *mut Tcb, result: &Result<(), InvocationError>) {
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
                Ok(()) => Self::write_reply(
                    thread,
                    ErrorCode::NoError,
                    &self.syscall.result[..self.syscall.result_len],
                ),
            }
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
                    let mut dest = (&raw mut (*buffer).msg).cast::<u64>().add(4);
                    for &word in tail {
                        kernel::store_word(dest, word);
                        dest = dest.add(1);
                    }
                    delivered = length;
                }
            }
            (*thread).frame.user.x[0] = 0;
            (*thread).frame.user.x[1] = MessageInfo::new(label.value(), delivered as u64).value();
        }
    }

    unsafe fn invoke_receive<const RAM_BASE: u64>(
        &mut self,
        thread: *mut Tcb,
        address: u64,
        blocking: bool,
        with_reply: bool,
    ) {
        // SAFETY: thread 和 CSpace 有效；失败在修改接收队列前转为能力故障。
        unsafe {
            let Some(slot) = self.receive_slot::<RAM_BASE>(thread, address) else {
                return;
            };
            let cap = &(*slot).cap;
            if !cap.rights().contains(CapRights::READ) {
                self.receive_invalid::<RAM_BASE>(thread, address);
                return;
            }
            match cap.kind() {
                Some(CapabilityKind::Endpoint) => {
                    let reply = if with_reply {
                        let address = (*thread).frame.user.x[6];
                        let Some(slot) = self.receive_slot::<RAM_BASE>(thread, address) else {
                            return;
                        };
                        if !(*slot).cap.is_kind(CapabilityKind::Reply) {
                            self.receive_invalid::<RAM_BASE>(thread, address);
                            return;
                        }
                        CapAddress::pointer::<Reply>(&(*slot).cap)
                    } else {
                        ptr::null_mut()
                    };
                    self.receive_ipc::<RAM_BASE>(thread, CapAddress::pointer(cap), blocking, reply);
                },
                Some(CapabilityKind::Notification) => {
                    let notification = CapAddress::pointer::<Notification>(cap);
                    if !(*notification).bound.is_null() && (*notification).bound != thread {
                        self.receive_invalid::<RAM_BASE>(thread, address);
                        return;
                    }
                    self.receive_signal(thread, notification, blocking);
                },
                _ => self.receive_invalid::<RAM_BASE>(thread, address),
            }
        }
    }

    unsafe fn receive_slot<const RAM_BASE: u64>(
        &mut self,
        thread: *mut Tcb,
        address: u64,
    ) -> Option<*mut CapabilitySlot> {
        // SAFETY: thread 持有有效 CSpace，失败通过自身故障能力处理。
        unsafe {
            match lookup_address((*thread).cap(TcbSlot::CSpace), address, false) {
                Ok(slot) => Some(slot),
                Err(error) => {
                    self.capability_fault::<RAM_BASE>(thread, address, true, error);
                    None
                },
            }
        }
    }

    unsafe fn receive_invalid<const RAM_BASE: u64>(&mut self, thread: *mut Tcb, address: u64) {
        // SAFETY: 同 receive_slot；类型和权限错误采用缺失能力故障布局。
        unsafe {
            self.capability_fault::<RAM_BASE>(
                thread,
                address,
                true,
                LookupError::MissingCapability { bits_left: 0 },
            );
        }
    }

    /// 每 100 个工作单元检查一次真正的抢占条件，避免无事件重启长操作。
    pub(crate) fn preemption_point<C: KernelConfig>(
        &mut self,
        current: *mut Tcb,
    ) -> Result<(), InvocationError> {
        self.preemption_point_with(|kernel| kernel.check_preemption::<C>(current))
    }

    fn preemption_point_with(
        &mut self,
        check: impl FnOnce(&mut Self) -> Result<(), InvocationError>,
    ) -> Result<(), InvocationError> {
        const WORK_UNITS_PER_PREEMPTION: usize = 100;

        self.syscall.operation_steps += 1;
        if self.syscall.operation_steps < WORK_UNITS_PER_PREEMPTION {
            return Ok(());
        }
        self.syscall.operation_steps = 0;
        check(self)
    }

    /// 已完成一个可独立提交的工作段，检查硬件中断和预算是否需要立即交回调度器。
    pub(crate) fn check_preemption<C: KernelConfig>(
        &mut self,
        current: *mut Tcb,
    ) -> Result<(), InvocationError> {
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

    use core::mem::MaybeUninit;
    use core::{array, ptr, slice};

    use config::TestBoard;
    use moa_boot::BootCpu;
    use moa_uapi::{
        CapData, CapRights, CpuState, ErrorCode, IpcBuffer, MessageInfo, PhysAddr, PowerControlOp,
        ReadRegistersFlags, Syscall, TcbOp, WriteRegistersFlags,
    };

    use super::{CapabilityKind, CapabilitySlot, Notification, Tcb, ThreadState};
    use crate::arch::TrapFrame;
    use crate::kernel::{CapAddress, KernelState, RawCap};
    use crate::object::{FrameCap, Mapping, Refill, SchedulingContext, TcbSlot};

    #[test]
    fn resolved_send_waits_for_budget_before_signalling() {
        let mut kernel = KernelState::test_storage();
        let mut thread = Tcb::STOPPED;
        let mut notification = Notification::new();
        let mut refills = [Refill::EMPTY; 2];
        // SAFETY: 本核独占线程、有效槽和指针指向的对象，整个测试期间地址稳定。
        unsafe {
            let mut sc = SchedulingContext::new(refills.as_mut_ptr(), 2);
            sc.configure_refills(0, 10, 100, 2, false);
            kernel.bind_sc(ptr::null_mut(), &raw mut sc, &raw mut thread);
            thread.state = ThreadState::Runnable;
            ptr::from_mut(&mut thread.frame)
                .byte_add(TrapFrame::FAULT_IP)
                .cast::<u64>()
                .write(0x1000);
            thread.frame.user.pc = 0x1004;
            let mut slot = CapabilitySlot::new(CapAddress::new_cap_from_phys(
                CapabilityKind::Notification,
                PhysAddr::from((&raw mut notification) as u64),
                8,
                CapRights::ALL,
            ));
            kernel.handle_invocation::<TestBoard, 0>(
                &raw mut thread,
                &raw mut slot,
                Syscall::Send,
                10,
            );
            assert!(!notification.pending);
            assert!(kernel.syscall.restore_registers);
            assert_eq!(thread.frame.user.pc, thread.frame.fault_ip());
            assert!(kernel.finish_schedule::<TestBoard, 0>(&raw mut thread, 10).is_null());
            assert_eq!(kernel.tick::<TestBoard, 0>(ptr::null_mut(), 100), &raw mut thread);
            kernel.handle_invocation::<TestBoard, 0>(
                &raw mut thread,
                &raw mut slot,
                Syscall::Send,
                101,
            );
            assert!(notification.pending);
            assert_eq!(notification.badge, 8);
        }
    }

    #[test]
    fn one_way_power_queries_execute_without_writing_a_reply() {
        const CPU: BootCpu = BootCpu { affinity: 0, resume: PhysAddr::from(0x1000) };
        let mut kernel = KernelState::test_storage();
        kernel.topology.cpus = slice::from_ref(&CPU);
        let mut thread = Tcb::STOPPED;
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
                kernel.invoke_slot::<TestBoard, 0>(&raw mut thread, &raw mut slot, syscall);
                assert_eq!(kernel.syscall.result_len, 1);
                assert_eq!(kernel.syscall.result[0], CpuState::Online.value());
                assert_eq!(thread.frame, saved);
            }
        }
    }

    #[test]
    fn tcb_register_transfer_uses_only_matching_buffer_slots() {
        let mut storage = MaybeUninit::<IpcBuffer>::uninit();
        let mut caller = Tcb::STOPPED;
        let mut target = Tcb::STOPPED;
        caller.state = ThreadState::Runnable;
        target.state = ThreadState::Runnable;
        let mut kernel = KernelState::test_storage();
        // SAFETY: 调用者、目标、能力槽和对齐缓冲区由本测试保活并独占。
        unsafe {
            let buffer = storage.as_mut_ptr();
            IpcBuffer::init(buffer).msg.fill(99);
            caller.buffer_ptr = buffer;
            let mut slot = CapabilitySlot::new(CapAddress::new_cap_from_phys(
                CapabilityKind::Tcb,
                PhysAddr::from((&raw mut target) as u64),
                0,
                CapRights::ALL,
            ));
            let request = |caller: &mut Tcb, op: TcbOp, flags: u64| {
                caller.frame.user.x[1..6].copy_from_slice(&[
                    MessageInfo::new(op.value(), 3).value(),
                    flags,
                    2,
                    4,
                    77,
                ]);
            };
            request(&mut caller, TcbOp::WriteRegisters, WriteRegistersFlags::RESUME_TARGET.value());
            kernel.invoke_slot::<TestBoard, 0>(&raw mut caller, &raw mut slot, Syscall::Call);
            assert_eq!(
                caller.frame.user.x[1],
                MessageInfo::new(ErrorCode::TruncatedMessage.value(), 0).value()
            );
            assert_eq!(target.frame.user.x[..7], [0; 7]);

            let frame = CapabilitySlot::new(
                FrameCap::new_frame(
                    PhysAddr::from(caller.buffer_ptr as u64),
                    Mapping::from(0),
                    CapRights::READ,
                    12,
                    false,
                )
                .into_raw(),
            );
            caller.slots[TcbSlot::IpcBuffer.value()] = frame;
            (&mut (*buffer).msg)[2..6].copy_from_slice(&[12, 13, 14, 15]);
            request(&mut caller, TcbOp::WriteRegisters, 0);
            kernel.invoke_slot::<TestBoard, 0>(&raw mut caller, &raw mut slot, Syscall::Call);
            assert_eq!(caller.frame.user.x[1], 0);
            assert_eq!(target.frame.user.x[..7], [0, 0, 12, 13, 14, 15, 0]);

            request(&mut caller, TcbOp::ReadRegisters, ReadRegistersFlags::SUSPEND_SOURCE.value());
            kernel.invoke_slot::<TestBoard, 0>(&raw mut caller, &raw mut slot, Syscall::Call);
            assert_eq!(
                caller.frame.user.x[1],
                MessageInfo::new(ErrorCode::TruncatedMessage.value(), 0).value()
            );
            assert_eq!(target.state, ThreadState::Runnable);

            caller.slots[TcbSlot::IpcBuffer.value()] = CapabilitySlot::new(
                FrameCap::new_frame(
                    PhysAddr::from(caller.buffer_ptr as u64),
                    Mapping::from(0),
                    CapRights::ALL,
                    12,
                    false,
                )
                .into_raw(),
            );
            (&mut (*buffer).msg)[2..6].fill(99);
            request(&mut caller, TcbOp::ReadRegisters, 0);
            kernel.invoke_slot::<TestBoard, 0>(&raw mut caller, &raw mut slot, Syscall::Send);
            assert_eq!((&mut (*buffer).msg)[..7], [99; 7]);
            kernel.invoke_slot::<TestBoard, 0>(&raw mut caller, &raw mut slot, Syscall::Call);
            assert_eq!(caller.frame.user.x[1..6], [0, 0, 2, 4, 77]);
            assert_eq!((&mut (*buffer).msg)[..7], [99, 99, 12, 13, 14, 15, 99]);
        }
    }

    #[test]
    fn signal_and_poll_only_modify_the_declared_result_register() {
        let mut notification = Notification::new();
        let mut thread = Tcb::STOPPED;
        let mut slots: [CapabilitySlot; 2] = array::from_fn(|_| CapabilitySlot::new(RawCap::EMPTY));
        let mut kernel = KernelState::test_storage();
        // SAFETY: CSpace、通知和线程在调用期间独占且地址稳定。
        unsafe {
            slots[1] = CapabilitySlot::new(CapAddress::new_cap_from_phys(
                CapabilityKind::Notification,
                PhysAddr::from(ptr::from_mut(&mut notification) as u64),
                0x90,
                CapRights::ALL,
            ));
            thread.slots[TcbSlot::CSpace.value()] = CapabilitySlot::new(RawCap::new_cnode(
                PhysAddr::from(slots.as_mut_ptr() as u64),
                CapData::cnode(0, 63).value(),
                CapRights::NONE,
                1,
            ));
            thread.state = ThreadState::Runnable;
            thread.frame.user.x[0] = 1;
            thread.frame.user.x[1] = MessageInfo::new(123, 4).value();
            thread.frame.user.x[2] = 11;
            thread.frame.user.x[3] = 22;
            thread.frame.user.x[4] = 33;
            thread.frame.user.x[5] = 44;
            thread.frame.user.x[6] = 55;
            thread.frame.user.x[7] = 66;
            let saved = thread.frame;
            let thread_ptr = ptr::from_mut(&mut thread);
            kernel.invoke_send::<TestBoard, 0>(thread_ptr, 1, Syscall::Send);
            assert_eq!(thread.frame, saved);
            assert!(notification.pending);
            kernel.invoke_receive::<0>(thread_ptr, 1, false, false);
            assert_eq!(thread.frame.user.x[0], 0x90);
            assert_eq!(&thread.frame.user.x[1..], &saved.user.x[1..]);
            kernel.invoke_receive::<0>(thread_ptr, 1, false, false);
            assert_eq!(thread.frame.user.x[0], 0);
            assert_eq!(&thread.frame.user.x[1..], &saved.user.x[1..]);
            thread.frame = saved;
            kernel.invoke_send::<TestBoard, 0>(thread_ptr, 0, Syscall::Send);
            assert_eq!(thread.frame, saved);
            kernel.invoke_send::<TestBoard, 0>(thread_ptr, 0, Syscall::Call);
            assert_eq!(
                MessageInfo::from(thread.frame.user.x[1]).label(),
                ErrorCode::IllegalOperation.value()
            );
            assert_eq!(thread.frame.user.x[0], 0);
            assert_eq!(thread.frame.user.x[2], 11);
            assert_eq!(thread.frame.user.x[7], 66);
        }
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
