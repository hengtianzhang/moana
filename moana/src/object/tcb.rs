// SPDX-License-Identifier: Apache-2.0
//! 线程控制、寄存器传输及线程内部能力槽的生命周期。

use core::ops::Range;
use core::ptr;

use moa_types::repr_enum;
use moa_uapi::{
    CapRights, CopyRegistersFlags, ErrorCode, IpcBuffer, LookupError, ReadRegistersFlags, TcbOp,
    UserContext, WriteRegistersFlags,
};

use super::{DebugContext, FpContext, FrameCap, Notification, Reply, SchedulingContext, cnode};
use crate::arch::TrapFrame;
use crate::config::KernelConfig;
use crate::kernel;
use crate::kernel::{
    Cap, CapabilityKind, CapabilitySlot, KernelState, RawCap, ThreadLinks, WaitQueue,
};
use crate::syscall::{Invocation, InvocationError};

repr_enum! {
    /// 线程的内核执行状态。
    pub(crate) enum ThreadState: u64, start = 0, step = 1 {
        /// 显式停止或没有可恢复的调用关系。
        Inactive,
        /// 可以参与调度，仍须检查 SC 预算。
        Runnable,
        /// 等待发送。
        Sending,
        /// 等待接收。
        Receiving,
        /// 等待通知。
        Waiting,
        /// 等待回复。
        Calling,
    }
}

repr_enum! {
    /// TCB 内部能力槽在连续槽数组中的索引。
    pub(crate) enum TcbSlot: usize, start = 0, step = 1 {
        CSpace,
        VSpace,
        IpcBuffer,
        FaultEndpoint,
        TimeoutEndpoint,
        DebugEndpoint,
    }
}

/// 线程对象，现场和能力直接留在对象内。
///
/// 快速路径只访问实际需要的字段，不把整个现场复制为请求对象。
/// 原始链接由内核独占维护，对象在删除最后一份能力前必须保持地址稳定。
#[repr(C)]
#[derive(Debug)]
pub(crate) struct Tcb {
    /// 已保存的用户寄存器；PC 是下一条待执行指令。
    pub(crate) frame: TrapFrame,
    pub(crate) state: ThreadState,
    pub(crate) priority: u8,
    pub(crate) mcp: u8,
    pub(crate) domain: u8,
    pub(crate) sc: *mut SchedulingContext,
    pub(crate) notification: *mut Notification,
    pub(crate) reply: *mut Reply,
    /// 当前等待队列。发送线程的指针由 `Endpoint::wait_queue` 从完整端点取得。
    pub(crate) wait_queue: *mut WaitQueue,
    pub(crate) wait_links: ThreadLinks,
    pub(crate) fault: u64,
    pub(crate) fp: *mut FpContext,
    /// 本次绑定以来已执行 FP/SIMD 指令，切回线程时需要恢复其硬件现场。
    pub(crate) fp_used: bool,
    pub(crate) slots: [CapabilitySlot; TcbSlot::ALL.len()],
    /// 绑定时计算的内核线性地址，使用前须检查 buffer 槽仍持有相应权限。
    pub(crate) buffer_ptr: *mut IpcBuffer,
    pub(crate) ready_links: ThreadLinks,
    /// 线程已链接到就绪队列或等待补充的同组线程环。
    pub(crate) queued: bool,
    pub(crate) release_leader: bool,
    pub(crate) release_links: ThreadLinks,
    /// 零表示直接就绪。大于本核已释放时刻表示仍在等待补充。
    pub(crate) release_at: u64,
    pub(crate) yield_to: *mut SchedulingContext,
    pub(crate) yield_reply: bool,
    pub(crate) debug: *mut DebugContext,
    pub(crate) fault_address: u64,
    pub(crate) fault_receive: bool,
    pub(crate) fault_pc: u64,
    pub(crate) fault_details: [u64; 3],
    pub(crate) lookup_fault: LookupError,
    pub(crate) send_badge: u64,
    // 同一 badge 的发送者按端点顺序成环，环首同时是按 badge 位查找的树节点。
    pub(crate) badge_links: ThreadLinks,
    pub(super) badge_children: [*mut Self; 2],
    pub(crate) send_rights: u64,
    pub(crate) send_call: bool,
    pub(crate) send_donate: bool,
}

impl Tcb {
    /// 构造停止的线程，不授予能力、预算或地址空间。
    pub(crate) const STOPPED: Self = Self {
        frame: TrapFrame::EMPTY,
        state: ThreadState::Inactive,
        priority: 0,
        mcp: 0,
        domain: 0,
        sc: ptr::null_mut(),
        notification: ptr::null_mut(),
        reply: ptr::null_mut(),
        wait_queue: ptr::null_mut(),
        wait_links: ThreadLinks::EMPTY,
        fault: 0,
        fp: ptr::null_mut(),
        fp_used: false,
        slots: [const { CapabilitySlot::new(RawCap::NULL) }; TcbSlot::ALL.len()],
        buffer_ptr: ptr::null_mut(),
        ready_links: ThreadLinks::EMPTY,
        queued: false,
        release_leader: false,
        release_links: ThreadLinks::EMPTY,
        release_at: 0,
        yield_to: ptr::null_mut(),
        yield_reply: false,
        debug: ptr::null_mut(),
        fault_address: 0,
        fault_receive: false,
        fault_pc: 0,
        fault_details: [0; 3],
        lookup_fault: LookupError::InvalidRoot,
        send_badge: 0,
        badge_links: ThreadLinks::EMPTY,
        badge_children: [ptr::null_mut(); 2],
        send_rights: 0,
        send_call: false,
        send_donate: false,
    };

    #[inline(always)]
    pub(crate) const fn cap(&self, slot: TcbSlot) -> &RawCap {
        &self.slots[slot.value()].cap
    }

    /// 读取本核当前 TCB 的指针，空指针表示尚未选中线程。
    #[inline]
    pub(crate) fn current() -> *mut Self {
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                let tcb: *mut Self;
                // SAFETY: 内核在 EL1 读取本核的线程指针。
                unsafe {
                    core::arch::asm!(
                        "mrs {}, tpidr_el1",
                        out(reg) tcb,
                        options(nomem, nostack, preserves_flags),
                    );
                }
                tcb
            }
            _ => unreachable!(),
        }
    }

    /// 设置本核当前 TCB 的指针，传入空指针可清除当前线程。
    ///
    /// # Safety
    /// 调用时须屏蔽异常。选中的 TCB 须由本核独占并保持地址稳定，
    /// 直到线程再次陷入内核并被换出。返回用户态前须准备好有效的 EL0 现场。
    #[inline]
    pub(crate) unsafe fn set_current(tcb: *mut Self) {
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                // SAFETY: 调用方保证本核独占线程选择及目标 TCB。
                unsafe {
                    core::arch::asm!(
                        "msr tpidr_el1, {}",
                        in(reg) tcb,
                        options(nostack, preserves_flags),
                    );
                }
            }
            _ => {
                let _ = tcb;
                unreachable!()
            }
        }
    }
}

impl Tcb {
    /// 安装或清空内部 Frame 槽后，记录 IPC buffer 在内核线性映射中的位置。
    pub(crate) const fn set_buffer_address(&mut self, user_address: u64, direct_map_offset: u64) {
        self.buffer_ptr = ptr::null_mut();
        if user_address != 0
            && let Some(cap) = FrameCap::try_from_raw(self.cap(TcbSlot::IpcBuffer))
        {
            let offset = user_address & ((1 << cap.size_bits()) - 1);
            self.buffer_ptr = (cap.physical() + direct_map_offset + offset) as *mut IpcBuffer;
        }
    }
}

/// 指向一个已初始化线程控制块的能力。
pub(crate) type TcbCap = Cap<{ CapabilityKind::Tcb.value() }>;

impl TcbCap {
    /// 创建控制指定线程的能力。
    ///
    /// # Safety
    /// `thread` 须指向已初始化且由本核保活的线程控制块。
    pub(crate) unsafe fn new_tcb(thread: *mut Tcb) -> Self {
        // SAFETY: 调用者保证线程控制块已经初始化并由本核持有。
        unsafe { Self::encode(0, RawCap::address_payload(thread as u64), CapRights::ALL) }
    }

    #[inline(always)]
    const fn thread(&self) -> *mut Tcb {
        self.as_raw().pointer()
    }
}

impl KernelState {
    pub(crate) unsafe fn invoke_tcb<C: KernelConfig, const RAM_BASE: u64>(
        &mut self,
        request: &Invocation,
        call: bool,
    ) -> Result<(), InvocationError> {
        let operation = TcbOp::try_from(request.label)
            .ok_or_else(|| InvocationError::new(ErrorCode::IllegalOperation))?;
        // SAFETY: 分发保证目标为存活 TCB，方法在写入前验证输入。
        unsafe {
            let thread = TcbCap::from_raw_unchecked(&(*request.slot).cap).thread();
            self.syscall.restore_registers |=
                needs_context_restore(operation, thread == request.thread);
            match operation {
                TcbOp::Configure => self.configure_thread::<C, RAM_BASE>(request, thread)?,
                TcbOp::SetCNode => self.set_cnode::<C, RAM_BASE>(request, thread)?,
                TcbOp::SetVSpace => self.set_vspace::<C, RAM_BASE>(request, thread)?,
                TcbOp::SetIpcBuffer => {
                    request.require(1, 1)?;
                    let address = request.word(0);
                    let cap = Self::buffer_cap::<RAM_BASE>(request.extra[0], address)?;
                    self.replace_ipc_buffer::<C, RAM_BASE>(
                        request.thread,
                        thread,
                        request.extra[0],
                        &cap,
                        address,
                    )?;
                },
                TcbOp::SetPriority | TcbOp::SetMcPriority => {
                    request.require(1, 1)?;
                    let priority = Self::authorized_priority(request.cap(0), request.word(0))?;
                    if operation == TcbOp::SetPriority {
                        self.set_priority(request.thread, thread, priority);
                    } else {
                        (*thread).mcp = priority;
                    }
                },
                TcbOp::SetFaultEndpoint | TcbOp::SetTimeoutEndpoint | TcbOp::SetDebugEndpoint => {
                    request.require(0, 1)?;
                    let cap = Self::fault_endpoint_cap::<RAM_BASE>(request.extra[0])?;
                    let slot = match operation {
                        TcbOp::SetFaultEndpoint => TcbSlot::FaultEndpoint,
                        TcbOp::SetTimeoutEndpoint => TcbSlot::TimeoutEndpoint,
                        TcbOp::SetDebugEndpoint => TcbSlot::DebugEndpoint,
                        _ => unreachable!(),
                    };
                    self.replace_thread_cap::<C, RAM_BASE>(
                        request.thread,
                        ptr::addr_of_mut!((*thread).slots[slot.value()]),
                        request.extra[0],
                        &cap,
                    )?;
                },
                TcbOp::ReadRegisters => self.read_registers(request, thread, call)?,
                TcbOp::WriteRegisters => self.write_registers(request, thread)?,
                TcbOp::CopyRegisters => self.copy_registers(request, thread)?,
                TcbOp::Suspend => self.suspend_thread(thread),
                TcbOp::Resume => self.resume_thread(request.thread, thread),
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
            Ok(())
        }
    }

    unsafe fn configure_thread<C: KernelConfig, const RAM_BASE: u64>(
        &mut self,
        request: &Invocation,
        thread: *mut Tcb,
    ) -> Result<(), InvocationError> {
        request.require(5, 3)?;
        // SAFETY: 先读取全部参数并验证源能力，再替换挂起线程的内部能力和入口现场。
        unsafe {
            if (*thread).state != ThreadState::Inactive {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
            let &[cnode_source, vspace_source, buffer_source] = &request.extra;
            let cnode_data = request.word(0);
            let ipc_buffer = request.word(1);
            let sp = request.word(2);
            let pc = request.word(3);
            let arg0 = request.word(4);
            let cnode = Self::cnode_cap::<RAM_BASE>(cnode_source, cnode_data)?;
            let vspace = Self::vspace_cap::<RAM_BASE>(vspace_source)?;
            let buffer = Self::buffer_cap::<RAM_BASE>(buffer_source, ipc_buffer)?;

            self.replace_thread_cap::<C, RAM_BASE>(
                request.thread,
                &raw mut (*thread).slots[TcbSlot::CSpace.value()],
                cnode_source,
                &cnode,
            )?;
            self.replace_vspace::<C, RAM_BASE>(request.thread, thread, vspace_source, &vspace)?;
            self.replace_ipc_buffer::<C, RAM_BASE>(
                request.thread,
                thread,
                buffer_source,
                &buffer,
                ipc_buffer,
            )?;
            let user = &mut (*thread).frame.user;
            user.sp = sp;
            user.pc = pc;
            user.x[0] = arg0;
            sanitize_context(thread);
            Ok(())
        }
    }

    unsafe fn set_cnode<C: KernelConfig, const RAM_BASE: u64>(
        &mut self,
        request: &Invocation,
        thread: *mut Tcb,
    ) -> Result<(), InvocationError> {
        request.require(1, 1)?;
        // SAFETY: 分发已解析源槽，内部 CSpace 槽使用单独派生的能力。
        unsafe {
            let source = request.extra[0];
            let cap = Self::cnode_cap::<RAM_BASE>(source, request.word(0))?;
            self.replace_thread_cap::<C, RAM_BASE>(
                request.thread,
                &raw mut (*thread).slots[TcbSlot::CSpace.value()],
                source,
                &cap,
            )
        }
    }

    unsafe fn cnode_cap<const RAM_BASE: u64>(
        source: *mut CapabilitySlot,
        cnode_data: u64,
    ) -> Result<RawCap, InvocationError> {
        // SAFETY: 源槽已经过调用者的 CSpace 查找。
        unsafe {
            let cap = &(*source).cap;
            if cap.kind() != CapabilityKind::CNode {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
            let cap =
                if cnode_data == 0 { cap } else { &cnode::update_data(cap, cnode_data, false)? };
            Self::derive_cap::<RAM_BASE>(source, cap)
        }
    }

    unsafe fn set_vspace<C: KernelConfig, const RAM_BASE: u64>(
        &mut self,
        request: &Invocation,
        thread: *mut Tcb,
    ) -> Result<(), InvocationError> {
        request.require(0, 1)?;
        // SAFETY: 分发已解析源槽，派生阶段校验 VSpace 已分配 ASID。
        unsafe {
            let source = request.extra[0];
            let cap = Self::vspace_cap::<RAM_BASE>(source)?;
            self.replace_vspace::<C, RAM_BASE>(request.thread, thread, source, &cap)
        }
    }

    unsafe fn vspace_cap<const RAM_BASE: u64>(
        source: *mut CapabilitySlot,
    ) -> Result<RawCap, InvocationError> {
        // SAFETY: 源槽已经过调用者的 CSpace 查找。
        unsafe {
            let cap = &(*source).cap;
            if cap.kind() != CapabilityKind::VSpace {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
            Self::derive_cap::<RAM_BASE>(source, cap)
        }
    }

    unsafe fn replace_vspace<C: KernelConfig, const RAM_BASE: u64>(
        &mut self,
        current: *mut Tcb,
        thread: *mut Tcb,
        source: *mut CapabilitySlot,
        cap: &RawCap,
    ) -> Result<(), InvocationError> {
        // SAFETY: 目标 TCB 有效，源槽和派生能力已经校验。
        unsafe {
            let old_vspace = (*thread).cap(TcbSlot::VSpace);
            let changed = old_vspace.address() != cap.address()
                || old_vspace.mapping().asid() != cap.mapping().asid();
            self.replace_thread_cap::<C, RAM_BASE>(
                current,
                &raw mut (*thread).slots[TcbSlot::VSpace.value()],
                source,
                cap,
            )?;
            if changed && !(*thread).debug.is_null() {
                self.clear_software_breakpoints::<C>((*thread).debug);
            }
            Ok(())
        }
    }

    unsafe fn replace_ipc_buffer<C: KernelConfig, const RAM_BASE: u64>(
        &mut self,
        current: *mut Tcb,
        thread: *mut Tcb,
        source: *mut CapabilitySlot,
        cap: &RawCap,
        address: u64,
    ) -> Result<(), InvocationError> {
        // SAFETY: 目标 TCB 有效，源槽、派生能力和地址已经校验。
        unsafe {
            self.replace_thread_cap::<C, RAM_BASE>(
                current,
                &raw mut (*thread).slots[TcbSlot::IpcBuffer.value()],
                source,
                cap,
            )?;
            (*thread).set_buffer_address(address, RAM_BASE);
            Ok(())
        }
    }

    unsafe fn buffer_cap<const RAM_BASE: u64>(
        source: *mut CapabilitySlot,
        address: u64,
    ) -> Result<RawCap, InvocationError> {
        if address == 0 {
            return Ok(RawCap::NULL);
        }
        if !moa_align::is_aligned(address, IpcBuffer::ALIGN as u64) {
            return Err(InvocationError::new(ErrorCode::AlignmentError));
        }
        // SAFETY: source 已由分发解析，即便停用缓冲区也要求该附带槽存在。
        unsafe {
            let cap = &(*source).cap;
            let Some(frame) = FrameCap::try_from_raw(cap) else {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            };
            if frame.is_device() {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
            Self::derive_cap::<RAM_BASE>(source, cap)
        }
    }

    unsafe fn fault_endpoint_cap<const RAM_BASE: u64>(
        source: *mut CapabilitySlot,
    ) -> Result<RawCap, InvocationError> {
        // SAFETY: 验证能力类型、权限并派生后才允许进入线程内部槽。
        unsafe {
            let cap = &(*source).cap;
            if cap.kind() == CapabilityKind::Null {
                return Ok(RawCap::NULL);
            }
            if !cap.can_call_endpoint() {
                return Err(InvocationError::argument(ErrorCode::InvalidCapability, 0));
            }
            Self::derive_cap::<RAM_BASE>(source, cap)
        }
    }

    unsafe fn replace_thread_cap<C: KernelConfig, const RAM_BASE: u64>(
        &mut self,
        current: *mut Tcb,
        destination: *mut CapabilitySlot,
        source: *mut CapabilitySlot,
        cap: &RawCap,
    ) -> Result<(), InvocationError> {
        // SAFETY: 目标为内部槽；删除旧引用后重新核对源，避免级联删除造成悬空能力。
        unsafe {
            self.delete_slot::<C, RAM_BASE>(current, destination)?;
            if cap.kind() != CapabilityKind::Null {
                if (*source).cap.kind() != cap.kind() || (*source).cap.address() != cap.address() {
                    return Err(InvocationError::new(ErrorCode::IllegalOperation));
                }
                Self::insert_cap(source, destination, *cap);
            }
            Ok(())
        }
    }

    unsafe fn authorized_priority(authority: &RawCap, value: u64) -> Result<u8, InvocationError> {
        if authority.kind() != CapabilityKind::Tcb {
            return Err(InvocationError::argument(ErrorCode::InvalidCapability, 0));
        }
        // SAFETY: 类型已验证，TCB 能力保活目标对象。
        let maximum = unsafe { (*authority.pointer::<Tcb>()).mcp };
        if value > u64::from(maximum) {
            return Err(InvocationError::range(0, u64::from(maximum)));
        }
        Ok(value.truncate())
    }

    pub(crate) unsafe fn set_priority(
        &mut self,
        current: *mut Tcb,
        thread: *mut Tcb,
        priority: u8,
    ) {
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
            if pending || thread != current {
                self.enqueue_ready(thread);
            }
        }
    }

    unsafe fn register_range(
        request: &Invocation,
        caps: usize,
    ) -> Result<Range<u8>, InvocationError> {
        request.require(3, caps)?;
        // SAFETY: 消息长度涵盖起点和数量。
        let (start, count) = unsafe { (request.word(1), request.word(2)) };
        if start > UserContext::WORDS {
            return Err(InvocationError::argument(ErrorCode::InvalidArgument, 1));
        }
        if count > UserContext::WORDS - start {
            return Err(InvocationError::argument(ErrorCode::InvalidArgument, 2));
        }
        Ok(start.truncate()..(start + count).truncate())
    }

    unsafe fn read_registers(
        &mut self,
        request: &Invocation,
        thread: *mut Tcb,
        call: bool,
    ) -> Result<(), InvocationError> {
        // SAFETY: 请求和目标线程由分发入口保活，校验范围时同时验证消息头长度。
        unsafe {
            let range = Self::register_range(request, 0)?;
            if thread == request.thread {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
            if range.is_empty() {
                return Err(InvocationError::argument(ErrorCode::InvalidArgument, 2));
            }
            // 单向发送可以挂起目标，只有 Call 才交付读取结果。
            let buffer = if call { Some((*request.thread).register_buffer(true)?) } else { None };
            if request.word(0) & ReadRegistersFlags::SUSPEND_SOURCE.value() != 0 {
                self.syscall.restore_registers = true;
                self.suspend_thread(thread);
            }
            if let Some(buffer) = buffer {
                let words = (&raw const (*thread).frame.user).cast::<u64>();
                kernel::store_registers(buffer, words, usize::from(range.start), range.len());
            }
            Ok(())
        }
    }

    unsafe fn write_registers(
        &mut self,
        request: &Invocation,
        thread: *mut Tcb,
    ) -> Result<(), InvocationError> {
        // SAFETY: 先验证范围、消息长度和线程身份，再访问目标现场及请求数据。
        unsafe {
            let range = Self::register_range(request, 0)?;
            let count = range.len();
            if thread == request.thread {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
            if count != 0 {
                let buffer = (*request.thread).register_buffer(false)?;
                let words = (&raw mut (*thread).frame.user).cast::<u64>();
                kernel::load_registers(buffer, words, usize::from(range.start), count);
                sanitize_context(thread);
            }
            if request.word(0) & WriteRegistersFlags::RESUME_TARGET.value() != 0 {
                self.syscall.restore_registers = true;
                self.resume_thread(request.thread, thread);
            }
            Ok(())
        }
    }

    unsafe fn copy_registers(
        &mut self,
        request: &Invocation,
        thread: *mut Tcb,
    ) -> Result<(), InvocationError> {
        // SAFETY: 两个 TCB 均被能力保活。范围经过校验，只在现场不重叠时复制。
        unsafe {
            let range = Self::register_range(request, 1)?;
            let cap = request.cap(0);
            if cap.kind() != CapabilityKind::Tcb {
                return Err(InvocationError::argument(ErrorCode::InvalidCapability, 0));
            }
            let source = cap.pointer::<Tcb>();
            let flags = CopyRegistersFlags::from(request.word(0));
            if flags.contains(CopyRegistersFlags::SUSPEND_SOURCE) {
                self.suspend_thread(source);
            }
            if source != thread && !range.is_empty() {
                let start = usize::from(range.start);
                let src = (&raw const (*source).frame.user).cast::<u64>();
                let dst = (&raw mut (*thread).frame.user).cast::<u64>();
                ptr::copy_nonoverlapping(src.add(start), dst.add(start), range.len());
                sanitize_context(thread);
            }
            if flags.contains(CopyRegistersFlags::RESUME_TARGET) {
                self.resume_thread(request.thread, thread);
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

    pub(crate) unsafe fn resume_thread(&mut self, current: *mut Tcb, thread: *mut Tcb) {
        // SAFETY: 不重复重启运行中的线程；取消阻塞后重新执行对应用户指令。
        unsafe {
            if (*thread).state == ThreadState::Runnable {
                return;
            }
            self.suspend_thread(thread);
            (*thread).state = ThreadState::Runnable;
            let sc = (*thread).sc;
            if !sc.is_null() && (*sc).sporadic() && thread != current {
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
        | TcbOp::SetCNode
        | TcbOp::SetVSpace
        | TcbOp::CopyRegisters
        | TcbOp::SetFaultEndpoint
        | TcbOp::SetTimeoutEndpoint
        | TcbOp::SetDebugEndpoint => true,
    }
}

pub(crate) unsafe fn sanitize_context(thread: *mut Tcb) {
    // SAFETY: 只允许 EL0 的 NZCV，单步状态由调试控制配置决定。
    unsafe {
        (*thread).frame.user.spsr &= 0xf0000000;
        (*thread)
            .frame
            .set_single_step((*thread).debug.as_ref().is_some_and(|d| d.single_step != 0));
    }
}
