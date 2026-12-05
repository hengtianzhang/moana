// SPDX-License-Identifier: Apache-2.0
//! 线程控制、寄存器传输及线程内部能力槽的生命周期。

use core::ops::Range;
use core::{ptr, slice};

use moa_align::is_aligned;
use moa_uapi::{
    CapRights, CopyRegistersFlags, ErrorCode, IpcBuffer, ReadRegistersFlags, TcbOp, UserContext,
    WriteRegistersFlags,
};

use super::cnode::update_data;
use super::ipc::load_word;
use super::{
    Capability, CapabilityKind, CapabilitySlot, Invocation, InvocationError, KernelEntry,
    Notification, SchedulingContext, Tcb, TcbSlot, ThreadState,
};
use crate::config::KernelConfig;

impl Tcb {
    /// 安装或清空内部 Frame 槽后，记录 IPC buffer 在内核线性映射中的位置。
    pub(crate) const fn set_buffer_address(&mut self, user_address: u64, direct_map_offset: u64) {
        self.buffer_ptr = if user_address == 0 {
            ptr::null_mut()
        } else {
            let cap = self.cap(TcbSlot::IpcBuffer);
            let offset = user_address & ((1 << cap.size_bits()) - 1);
            (cap.address() + direct_map_offset + offset) as *mut IpcBuffer
        };
    }
}

impl<C: KernelConfig, const RAM_BASE: u64> KernelEntry<'_, C, RAM_BASE> {
    pub(crate) unsafe fn invoke_tcb<'r>(
        &mut self,
        request: &'r Invocation,
    ) -> Result<Option<&'r [u64]>, InvocationError> {
        let operation = TcbOp::try_from(request.label)
            .ok_or_else(|| InvocationError::new(ErrorCode::IllegalOperation))?;
        // SAFETY: 分发保证目标为存活 TCB，方法在写入前验证输入。
        unsafe {
            let thread = (*request.slot).cap.pointer::<Tcb>();
            self.syscall.restore_registers |=
                needs_context_restore(operation, thread == request.thread);
            match operation {
                TcbOp::Configure | TcbOp::SetSpace => {
                    self.set_thread_space(request, thread, operation)?;
                },
                TcbOp::SetIpcBuffer => {
                    request.require(1, 1)?;
                    let address = request.word(0);
                    let cap = Self::buffer_cap(request.extra[0], address)?;
                    self.replace_thread_cap(
                        ptr::addr_of_mut!((*thread).slots[TcbSlot::IpcBuffer.value()]),
                        request.extra[0],
                        &cap,
                    )?;
                    (*thread).set_buffer_address(address, RAM_BASE);
                },
                TcbOp::SetPriority | TcbOp::SetMcPriority => {
                    request.require(1, 1)?;
                    let priority = Self::authorized_priority(request.cap(0), request.word(0))?;
                    if operation == TcbOp::SetPriority {
                        self.set_priority(thread, priority);
                    } else {
                        (*thread).mcp = priority;
                    }
                },
                TcbOp::SetSchedParams => self.set_sched_params(request, thread)?,
                TcbOp::SetTimeoutEndpoint | TcbOp::SetDebugEndpoint => {
                    request.require(0, 1)?;
                    let cap = Self::fault_endpoint_cap(request.extra[0], 0)?;
                    let slot = if operation == TcbOp::SetTimeoutEndpoint {
                        TcbSlot::TimeoutEndpoint
                    } else {
                        TcbSlot::DebugEndpoint
                    };
                    self.replace_thread_cap(
                        ptr::addr_of_mut!((*thread).slots[slot.value()]),
                        request.extra[0],
                        &cap,
                    )?;
                },
                TcbOp::ReadRegisters => {
                    let range = self.read_registers(request, thread)?;
                    // 此请求持有目标能力到回复完成，且目标和调用者为不同线程。
                    let words = (&raw const (*thread).frame.user).cast::<u64>();
                    return Ok(Some(slice::from_raw_parts(
                        words.add(usize::from(range.start)),
                        range.len(),
                    )));
                },
                TcbOp::WriteRegisters => self.write_registers(request, thread)?,
                TcbOp::CopyRegisters => self.copy_registers(request, thread)?,
                TcbOp::Suspend => self.suspend_thread(thread),
                TcbOp::Resume => self.resume_thread(thread),
                TcbOp::BindNotification => {
                    request.require(0, 1)?;
                    let cap = request.cap(0);
                    if cap.kind() != CapabilityKind::Notification
                        || !cap.rights().contains(CapRights::READ)
                        || !(*thread).notification.is_null()
                    {
                        return Err(InvocationError::new(ErrorCode::IllegalOperation));
                    }
                    let notification = cap.pointer::<Notification>();
                    if !(*notification).bound.is_null() || !(*notification).waiters.head.is_null() {
                        return Err(InvocationError::new(ErrorCode::IllegalOperation));
                    }
                    (*notification).bound = thread;
                    (*thread).notification = notification;
                },
                TcbOp::UnbindNotification => {
                    let notification = (*thread).notification;
                    if notification.is_null() {
                        return Err(InvocationError::new(ErrorCode::IllegalOperation));
                    }
                    (*notification).bound = ptr::null_mut();
                    (*thread).notification = ptr::null_mut();
                },
            }
            Ok(None)
        }
    }

    unsafe fn set_thread_space(
        &mut self,
        request: &Invocation,
        thread: *mut Tcb,
        operation: TcbOp,
    ) -> Result<(), InvocationError> {
        let configure = operation == TcbOp::Configure;
        request.require(if configure { 3 } else { 2 }, 3)?;
        // SAFETY: 各内部槽都使用从用户能力派生的独立引用。
        unsafe {
            let csource = request.extra[usize::from(!configure)];
            let vsource = request.extra[usize::from(!configure) + 1];
            let ccap = &(*csource).cap;
            let vcap = &(*vsource).cap;
            if ccap.kind() != CapabilityKind::CNode || vcap.kind() != CapabilityKind::VSpace {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
            let data = request.word(0);
            let ccap = if data == 0 { ccap } else { &update_data(ccap, data, false)? };
            let ccap = Self::derive_cap(csource, ccap)?;
            let vcap = Self::derive_cap(vsource, vcap)?;
            let address = if configure { request.word(2) } else { 0 };
            let third_cap = if configure {
                Self::buffer_cap(request.extra[2], address)?
            } else {
                Self::fault_endpoint_cap(request.extra[0], 0)?
            };
            self.replace_thread_cap(
                ptr::addr_of_mut!((*thread).slots[TcbSlot::CSpace.value()]),
                csource,
                &ccap,
            )?;
            let old_vspace = (*thread).cap(TcbSlot::VSpace);
            let changed = old_vspace.address() != vcap.address()
                || old_vspace.mapping().asid() != vcap.mapping().asid();
            self.replace_thread_cap(
                ptr::addr_of_mut!((*thread).slots[TcbSlot::VSpace.value()]),
                vsource,
                &vcap,
            )?;
            if changed && !(*thread).debug.is_null() {
                self.clear_software_breakpoints((*thread).debug);
            }
            if configure {
                self.replace_thread_cap(
                    ptr::addr_of_mut!((*thread).slots[TcbSlot::IpcBuffer.value()]),
                    request.extra[2],
                    &third_cap,
                )?;
                (*thread).set_buffer_address(address, RAM_BASE);
            } else {
                self.replace_thread_cap(
                    ptr::addr_of_mut!((*thread).slots[TcbSlot::FaultEndpoint.value()]),
                    request.extra[0],
                    &third_cap,
                )?;
            }
            Ok(())
        }
    }

    unsafe fn buffer_cap(
        source: *mut CapabilitySlot,
        address: u64,
    ) -> Result<Capability, InvocationError> {
        if address == 0 {
            return Ok(Capability::NULL);
        }
        if !is_aligned(address, IpcBuffer::ALIGN as u64) {
            return Err(InvocationError::new(ErrorCode::AlignmentError));
        }
        // SAFETY: source 已由分发解析，即便停用缓冲区也要求该附带槽存在。
        unsafe {
            let cap = &(*source).cap;
            if cap.kind() != CapabilityKind::Frame || cap.device() {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
            Self::derive_cap(source, cap)
        }
    }

    unsafe fn fault_endpoint_cap(
        source: *mut CapabilitySlot,
        index: u64,
    ) -> Result<Capability, InvocationError> {
        // SAFETY: 验证能力类型、权限并派生后才允许进入线程内部槽。
        unsafe {
            let cap = &(*source).cap;
            if cap.kind() == CapabilityKind::Null {
                return Ok(Capability::NULL);
            }
            if !cap.can_call_endpoint() {
                return Err(InvocationError::argument(ErrorCode::InvalidCapability, index));
            }
            Self::derive_cap(source, cap)
        }
    }

    unsafe fn replace_thread_cap(
        &mut self,
        destination: *mut CapabilitySlot,
        source: *mut CapabilitySlot,
        cap: &Capability,
    ) -> Result<(), InvocationError> {
        // SAFETY: 目标为内部槽；删除旧引用后重新核对源，避免级联删除造成悬空能力。
        unsafe {
            self.delete_slot(destination)?;
            if cap.kind() != CapabilityKind::Null {
                if (*source).cap.kind() != cap.kind() || (*source).cap.address() != cap.address() {
                    return Err(InvocationError::new(ErrorCode::IllegalOperation));
                }
                Self::insert_cap(source, destination, *cap);
            }
            Ok(())
        }
    }

    unsafe fn authorized_priority(
        authority: &Capability,
        value: u64,
    ) -> Result<u8, InvocationError> {
        if authority.kind() != CapabilityKind::Tcb {
            return Err(InvocationError::argument(ErrorCode::InvalidCapability, 0));
        }
        // SAFETY: 类型已验证，TCB 能力保活目标对象。
        let maximum = unsafe { (*authority.pointer::<Tcb>()).mcp };
        if value > u64::from(maximum) {
            return Err(InvocationError::range(0, u64::from(maximum)));
        }
        Ok(u8::try_from(value).unwrap())
    }

    pub(crate) unsafe fn set_priority(&mut self, thread: *mut Tcb, priority: u8) {
        // SAFETY: 必须在改变优先级之前，从使用旧优先级索引的队列摘除。
        unsafe {
            let pending = (*thread).release_at > self.sched.released_through;
            self.remove_release(thread);
            self.dequeue_ready(thread);
            let queue = (*thread).wait_queue;
            if !queue.is_null() {
                Self::remove_waiter(thread);
            }
            (*thread).priority = priority;
            if !queue.is_null() {
                self.append_waiter(queue, thread);
            }
            if pending || thread != self.current {
                self.enqueue_ready(thread);
            }
        }
    }

    unsafe fn set_sched_params(
        &mut self,
        request: &Invocation,
        thread: *mut Tcb,
    ) -> Result<(), InvocationError> {
        request.require(2, 3)?;
        // SAFETY: 先完成所有权限、优先级和绑定检查，再提交修改。
        unsafe {
            let authority = request.cap(0);
            let mcp = Self::authorized_priority(authority, request.word(0))?;
            let priority = Self::authorized_priority(authority, request.word(1))?;
            let sc_cap = request.cap(1);
            let sc = match sc_cap.kind() {
                CapabilityKind::Null => {
                    if thread == request.thread {
                        return Err(InvocationError::new(ErrorCode::IllegalOperation));
                    }
                    ptr::null_mut()
                },
                CapabilityKind::SchedulingContext => {
                    let sc = sc_cap.pointer::<SchedulingContext>();
                    self.check_sc_bind(sc, thread, true)?;
                    sc
                },
                _ => return Err(InvocationError::argument(ErrorCode::InvalidCapability, 1)),
            };
            let fault = Self::fault_endpoint_cap(request.extra[2], 2)?;
            self.replace_thread_cap(
                ptr::addr_of_mut!((*thread).slots[TcbSlot::FaultEndpoint.value()]),
                request.extra[2],
                &fault,
            )?;
            if sc.is_null() {
                if !(*thread).sc.is_null() {
                    self.unbind_sc_thread((*thread).sc);
                }
            } else if (*thread).sc != sc {
                self.bind_sc(sc, thread);
            }
            (*thread).mcp = mcp;
            self.set_priority(thread, priority);
            Ok(())
        }
    }

    unsafe fn register_range(request: &Invocation) -> Result<Range<u8>, InvocationError> {
        request.require(3, 0)?;
        // SAFETY: 消息长度涵盖起点和数量。
        let (start, count) = unsafe { (request.word(1), request.word(2)) };
        if start > UserContext::WORDS {
            return Err(InvocationError::argument(ErrorCode::InvalidArgument, 1));
        }
        if count > UserContext::WORDS - start {
            return Err(InvocationError::argument(ErrorCode::InvalidArgument, 2));
        }
        Ok(u8::try_from(start).unwrap()..u8::try_from(start + count).unwrap())
    }

    unsafe fn read_registers(
        &mut self,
        request: &Invocation,
        thread: *mut Tcb,
    ) -> Result<Range<u8>, InvocationError> {
        // SAFETY: 请求和目标线程由分发入口保活，校验范围时同时验证消息头长度。
        unsafe {
            let range = Self::register_range(request)?;
            if thread == request.thread {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
            if range.is_empty() {
                return Err(InvocationError::argument(ErrorCode::InvalidArgument, 2));
            }
            if request.word(0) & ReadRegistersFlags::SUSPEND_SOURCE.value() != 0 {
                self.syscall.restore_registers = true;
                self.suspend_thread(thread);
            }
            Ok(range)
        }
    }

    unsafe fn write_registers(
        &mut self,
        request: &Invocation,
        thread: *mut Tcb,
    ) -> Result<(), InvocationError> {
        // SAFETY: 先验证范围、消息长度和线程身份，再访问目标现场及请求数据。
        unsafe {
            let range = Self::register_range(request)?;
            let count = range.len();
            request.require(3 + count, 0)?;
            if thread == request.thread {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
            let words = ptr::from_mut(&mut (*thread).frame.user).cast::<u64>();
            let words = slice::from_raw_parts_mut(words.add(usize::from(range.start)), count);
            if let Some((first, tail)) = words.split_first_mut() {
                *first = request.word(3);
                if !tail.is_empty() {
                    let buffer = (*request.thread).ipc_buffer(false);
                    let mut source = (&raw mut (*buffer).msg).cast::<u64>().add(4);
                    for word in tail {
                        *word = load_word(source);
                        source = source.add(1);
                    }
                }
                sanitize_context(thread);
            }
            if request.word(0) & WriteRegistersFlags::RESUME_TARGET.value() != 0 {
                self.syscall.restore_registers = true;
                self.resume_thread(thread);
            }
            Ok(())
        }
    }

    unsafe fn copy_registers(
        &mut self,
        request: &Invocation,
        thread: *mut Tcb,
    ) -> Result<(), InvocationError> {
        request.require(1, 1)?;
        // SAFETY: 两个 TCB 均被能力保活。只有源和目标不同才同时借用现场。
        unsafe {
            let cap = request.cap(0);
            if cap.kind() != CapabilityKind::Tcb {
                return Err(InvocationError::argument(ErrorCode::InvalidCapability, 0));
            }
            let source = cap.pointer::<Tcb>();
            let flags = CopyRegistersFlags::from(request.word(0));
            if flags.contains(CopyRegistersFlags::SUSPEND_SOURCE) {
                self.suspend_thread(source);
            }
            if source != thread {
                (*thread).frame.copy_user_registers(&(*source).frame, flags);
            }
            sanitize_context(thread);
            if flags.contains(CopyRegistersFlags::RESUME_TARGET) {
                self.resume_thread(thread);
            }
            Ok(())
        }
    }

    pub(crate) unsafe fn suspend_thread(&mut self, thread: *mut Tcb) {
        // SAFETY: 先取消 IPC 及调度链接，再发布停止状态。
        unsafe {
            let state = (*thread).state;
            let fault = (*thread).fault;
            if fault != 0 {
                (*thread).frame.user.pc = (*thread).fault_pc;
            } else if state != ThreadState::Inactive && state != ThreadState::Runnable {
                (*thread).frame.user.pc = (*thread).frame.user.pc.saturating_sub(4);
            }
            self.cancel_ipc(thread);
        }
    }

    pub(crate) unsafe fn resume_thread(&mut self, thread: *mut Tcb) {
        // SAFETY: 不重复重启运行中的线程；取消阻塞后重新执行对应用户指令。
        unsafe {
            if (*thread).state == ThreadState::Runnable {
                return;
            }
            self.suspend_thread(thread);
            (*thread).state = ThreadState::Runnable;
            let sc = (*thread).sc;
            if !sc.is_null() && (*sc).sporadic() && thread != self.current {
                (*sc).unblock(self.sched.now);
            }
            self.enqueue_ready(thread);
        }
    }
}

// 调用者自身的硬件现场被修改，或内部能力替换可能级联删除对象时，需要完整恢复。
const fn needs_context_restore(operation: TcbOp, current: bool) -> bool {
    match operation {
        TcbOp::Suspend | TcbOp::Resume => current,
        TcbOp::ReadRegisters
        | TcbOp::WriteRegisters
        | TcbOp::SetPriority
        | TcbOp::SetMcPriority
        | TcbOp::SetIpcBuffer
        | TcbOp::BindNotification
        | TcbOp::UnbindNotification => false,
        TcbOp::Configure
        | TcbOp::SetSpace
        | TcbOp::CopyRegisters
        | TcbOp::SetSchedParams
        | TcbOp::SetTimeoutEndpoint
        | TcbOp::SetDebugEndpoint => true,
    }
}

pub(super) unsafe fn sanitize_context(thread: *mut Tcb) {
    // SAFETY: 只允许 EL0 的 NZCV，单步状态由调试控制配置决定。
    unsafe {
        (*thread).frame.user.spsr &= 0xf0000000;
        (*thread)
            .frame
            .set_single_step((*thread).debug.as_ref().is_some_and(|d| d.single_step != 0));
    }
}
