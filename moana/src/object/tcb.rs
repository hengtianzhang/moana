// SPDX-License-Identifier: Apache-2.0
//! 线程控制、寄存器传输及线程内部能力槽的生命周期。

use core::mem::offset_of;
use core::ops::Range;
use core::ptr;

use moa_time::Tick;
use moa_types::repr_enum;
use moa_uapi::{
    CapData, CapRights, CopyRegistersFlags, ErrorCode, IpcBuffer, PhysAddr, ReadRegistersFlags,
    TcbOp, UserContext, WriteRegistersFlags,
};

use super::{
    CNodeCap, DebugContext, FpContext, FrameCap, Notification, NotificationCap, PmuContext, Reply,
    RetypeProgress, SchedContext,
};
use crate::arch::{self, TrapFrame};
use crate::config::KernelConfig;
use crate::kernel::{
    CacheProgress, Cap, CapabilityKind, CapabilitySlot, FaultState, KernelState, Mapping,
    PendingSend, RawCap, ThreadLinks, WaitQueue,
};
use crate::syscall::{Invocation, InvocationError, Result};

repr_enum! {
    /// 线程的内核执行状态。
    pub(crate) enum ThreadState: u64, start = 0, step = 1 {
        /// 可以参与调度，仍须检查 SC 预算。
        Runnable,
        /// 显式停止或没有可恢复的调用关系。
        Inactive,
        /// 阻塞在 Endpoint 的发送队列，等待接收方。
        WaitSend,
        /// 阻塞在 Endpoint 的接收队列，等待发送方。
        WaitRecv,
        /// 阻塞在 Notification 的等待队列，等待信号。
        WaitNtfn,
        /// 请求已交付，等待已建立的 Reply 关系完成。
        WaitReply,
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
    // 执行现场。
    pub(crate) frame: TrapFrame,
    pub(crate) fp: *mut FpContext,
    pub(crate) fp_used: bool,

    // 调度和预算。
    pub(crate) state: ThreadState,
    pub(crate) sc: *mut SchedContext,
    pub(crate) priority: u8,
    pub(crate) mcp: u8,
    pub(crate) domain: u8,
    /// 线程已链接到就绪队列或等待补充的同组线程环。
    pub(crate) queued: bool,
    /// 预算释放树的节点高度。零表示本线程不是组首。
    pub(crate) release_height: u8,
    pub(crate) yield_reply: bool,
    pub(crate) ready_links: ThreadLinks,
    pub(crate) release_children: [*mut Self; 2],
    /// 零表示直接就绪。大于本核已释放时刻表示仍在等待补充。
    pub(crate) release_at: Tick,
    pub(crate) yield_to: *mut SchedContext,

    // IPC 等待和回复。
    pub(crate) notification: *mut Notification,
    pub(crate) reply: *mut Reply,
    /// 当前等待队列。发送线程的指针由 `Endpoint::wait_queue` 从完整端点取得。
    pub(crate) wait_queue: *mut WaitQueue,
    pub(crate) wait_links: ThreadLinks,

    // 内部能力槽和 IPC buffer。
    pub(crate) slots: [CapabilitySlot; TcbSlot::ALL.len()],
    /// 绑定时计算的内核线性地址，使用前须检查 buffer 槽仍持有相应权限。
    pub(crate) ipcbuf: *mut IpcBuffer,

    // 阻塞发送与发送队列的 badge 索引。
    pub(crate) pending_send: PendingSend,
    // 同一 badge 的发送者按端点顺序成环，环首同时是按 badge 位查找的树节点。
    pub(crate) badge_links: ThreadLinks,
    pub(super) badge_children: [*mut Self; 2],

    // 故障和调试。
    pub(crate) fault: FaultState,
    pub(crate) debug: *mut DebugContext,
    pub(crate) pmu: *mut PmuContext,

    pub(super) retype: RetypeProgress,
    pub(crate) cache_progress: CacheProgress,
}

impl Tcb {
    /// 构造停止的线程，不授予能力、预算或地址空间。
    pub(crate) const fn new() -> Self {
        Self {
            frame: TrapFrame::EMPTY,
            fp: ptr::null_mut(),
            fp_used: false,

            state: ThreadState::Inactive,
            sc: ptr::null_mut(),
            priority: 0,
            mcp: 0,
            domain: 0,
            queued: false,
            release_height: 0,
            yield_reply: false,
            ready_links: ThreadLinks::EMPTY,
            release_children: [ptr::null_mut(); 2],
            release_at: Tick::ZERO,
            yield_to: ptr::null_mut(),

            notification: ptr::null_mut(),
            reply: ptr::null_mut(),
            wait_queue: ptr::null_mut(),
            wait_links: ThreadLinks::EMPTY,

            slots: [const { CapabilitySlot::new(RawCap::EMPTY) }; TcbSlot::ALL.len()],
            ipcbuf: ptr::null_mut(),

            pending_send: PendingSend::EMPTY,
            badge_links: ThreadLinks::EMPTY,
            badge_children: [ptr::null_mut(); 2],

            fault: FaultState::EMPTY,
            debug: ptr::null_mut(),
            pmu: ptr::null_mut(),

            retype: RetypeProgress::EMPTY,
            cache_progress: CacheProgress::EMPTY,
        }
    }

    #[inline(always)]
    pub(crate) const fn cap(&self, slot: TcbSlot) -> &RawCap {
        &self.slots[slot.value()].cap
    }

    /// 根据目标线程的调试状态规范用户现场。
    ///
    /// # Safety
    /// 已绑定的调试上下文须仍然有效，并由本核维护。
    pub(crate) unsafe fn sanitize_context(&mut self) {
        // SAFETY: 调用方保活调试上下文，空指针表示未绑定。
        let single_step = unsafe { self.debug.as_ref() }.is_some_and(|d| d.step.remaining != 0);
        self.frame.sanitize_spsr(single_step);
        self.cache_progress.cancel_if_redirected(&self.frame);
    }

    /// 读取本核当前 TCB 的指针，空指针表示尚未选中线程。
    #[inline(always)]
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
            },
            _ => unreachable!(),
        }
    }

    /// 设置本核当前 TCB 的指针，传入空指针可清除当前线程。
    ///
    /// # Safety
    /// 调用时须屏蔽异常。选中的 TCB 须由本核独占并保持地址稳定，
    /// 直到线程再次陷入内核并被换出。返回用户态前须准备好有效的 EL0 现场。
    #[inline(always)]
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
            },
            _ => {
                let _ = tcb;
                unreachable!()
            },
        }
    }
}

/// 指向一个已初始化线程控制块的能力。
pub(crate) type TcbCap = Cap<{ CapabilityKind::Tcb }>;

impl TcbCap {
    /// 创建控制指定线程的能力。
    ///
    /// # Safety
    /// 物理地址须指向已初始化且由本核保活的线程控制块。
    pub(crate) const unsafe fn new_tcb(physical: PhysAddr) -> Self {
        // SAFETY: 调用者保证线程控制块已经初始化并由本核持有。
        unsafe { Self::new_with_rights_phys(CapRights::ALL, physical) }
    }

    /// # Safety
    /// 地址须指向对齐、已清零且由本核独占的 TCB 存储。
    pub(super) const unsafe fn retype<C: KernelConfig>(physical: PhysAddr) -> Self {
        // SAFETY: Retype 已清零存储，枚举初始化后才发布能力。
        unsafe {
            let thread = arch::phys_to_virt_ptr::<C, Tcb>(physical);
            (&raw mut (*thread).state).write(ThreadState::Inactive);
            FaultState::init_zeroed(&raw mut (*thread).fault);
            Self::new_tcb(physical)
        }
    }

    #[inline(always)]
    const fn thread<C: KernelConfig>(&self) -> *mut Tcb {
        self.as_raw().pointer::<C, _>()
    }
}

impl KernelState {
    /// 解除线程绑定，交给能力槽删除流程逐步清空内部槽。
    pub(crate) unsafe fn finalise_tcb<C: KernelConfig>(
        &mut self,
        current: *mut Tcb,
        cap: &RawCap,
    ) -> RawCap {
        // SAFETY: 最后一份 TCB 能力仍保活线程及其内部能力槽。
        unsafe {
            let thread = cap.pointer::<C, Tcb>();
            Self::cancel_retype(thread);
            if !(*thread).fp.is_null() {
                self.detach_fp_context(current, (*thread).fp);
            }
            if !(*thread).debug.is_null() {
                self.detach_debug(current, (*thread).debug);
            }
            if !(*thread).pmu.is_null() {
                self.detach_pmu((*thread).pmu);
            }
            self.cancel_ipc(thread);
            if !(*thread).sc.is_null() {
                (*(*thread).sc).owner = ptr::null_mut();
                (*thread).sc = ptr::null_mut();
            }
            if !(*thread).notification.is_null() {
                (*(*thread).notification).bound = ptr::null_mut();
                (*thread).notification = ptr::null_mut();
            }
            let slots = cap.physical_address().value() + offset_of!(Tcb, slots) as u64;
            RawCap::new_with_phys_data(
                CapabilityKind::Zombie,
                PhysAddr::from(slots),
                TcbSlot::ALL.len() as u64,
            )
        }
    }

    pub(crate) unsafe fn invoke_tcb<C: KernelConfig>(
        &mut self,
        request: &Invocation,
        call: bool,
    ) -> Result<()> {
        let operation = TcbOp::try_from(request.label)
            .ok_or_else(|| InvocationError::new(ErrorCode::IllegalOperation))?;
        // SAFETY: 分发保证目标为存活 TCB，方法在写入前验证输入。
        unsafe {
            let thread = TcbCap::unchecked_from(&(*request.slot).cap).thread::<C>();
            self.syscall.restore_registers |=
                needs_context_restore(operation, thread == request.thread);
            match operation {
                TcbOp::Configure => self.configure_thread::<C>(request, thread)?,
                TcbOp::SetCNode => self.set_cnode::<C>(request, thread)?,
                TcbOp::SetVSpace => self.set_vspace::<C>(request, thread)?,
                TcbOp::SetIpcBuffer => {
                    request.require(1, 1)?;
                    let address = request.word(0);
                    let cap = Self::buffer_cap(request.extra[0], address)?;
                    self.replace_ipc_buffer::<C>(
                        request.thread,
                        thread,
                        request.extra[0],
                        &cap,
                        address,
                    )?;
                },
                TcbOp::SetPriority | TcbOp::SetMcPriority => {
                    request.require(1, 1)?;
                    let priority = Self::authorized_priority::<C>(request.cap(0), request.word(0))?;
                    if operation == TcbOp::SetPriority {
                        self.set_priority(request.thread, thread, priority);
                    } else {
                        (*thread).mcp = priority;
                    }
                },
                TcbOp::SetFaultEndpoint | TcbOp::SetTimeoutEndpoint | TcbOp::SetDebugEndpoint => {
                    request.require(0, 1)?;
                    let cap = Self::fault_endpoint_cap(request.extra[0])?;
                    let slot = match operation {
                        TcbOp::SetFaultEndpoint => TcbSlot::FaultEndpoint,
                        TcbOp::SetTimeoutEndpoint => TcbSlot::TimeoutEndpoint,
                        TcbOp::SetDebugEndpoint => TcbSlot::DebugEndpoint,
                        _ => unreachable!(),
                    };
                    self.replace_thread_cap::<C>(
                        request.thread,
                        ptr::addr_of_mut!((*thread).slots[slot.value()]),
                        request.extra[0],
                        &cap,
                    )?;
                },
                TcbOp::ReadRegisters => self.read_registers(request, thread, call)?,
                TcbOp::WriteRegisters => self.write_registers(request, thread)?,
                TcbOp::CopyRegisters => self.copy_registers::<C>(request, thread)?,
                TcbOp::Suspend => self.suspend_thread(thread),
                TcbOp::Resume => self.resume_thread(request.thread, thread),
                TcbOp::BindNotification => {
                    request.require(0, 1)?;
                    let cap = request.cap(0);
                    if !cap.is_kind(CapabilityKind::Notification)
                        || !cap.rights().contains(CapRights::READ)
                        || !(*thread).notification.is_null()
                    {
                        return Err(InvocationError::new(ErrorCode::IllegalOperation));
                    }
                    let notification = NotificationCap::unchecked_from(cap).notification::<C>();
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

    unsafe fn configure_thread<C: KernelConfig>(
        &mut self,
        request: &Invocation,
        thread: *mut Tcb,
    ) -> Result<()> {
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
            let cnode = Self::cnode_cap(cnode_source, cnode_data)?;
            let vspace = Self::vspace_cap(vspace_source)?;
            let buffer = Self::buffer_cap(buffer_source, ipc_buffer)?;

            self.replace_thread_cap::<C>(
                request.thread,
                &raw mut (*thread).slots[TcbSlot::CSpace.value()],
                cnode_source,
                &cnode,
            )?;
            self.replace_thread_cap::<C>(
                request.thread,
                &raw mut (*thread).slots[TcbSlot::VSpace.value()],
                vspace_source,
                &vspace,
            )?;
            self.replace_ipc_buffer::<C>(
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
            (*thread).sanitize_context();
            Ok(())
        }
    }

    unsafe fn set_cnode<C: KernelConfig>(
        &mut self,
        request: &Invocation,
        thread: *mut Tcb,
    ) -> Result<()> {
        request.require(1, 1)?;
        // SAFETY: 分发已解析源槽，内部 CSpace 槽使用单独派生的能力。
        unsafe {
            let source = request.extra[0];
            let cap = Self::cnode_cap(source, request.word(0))?;
            self.replace_thread_cap::<C>(
                request.thread,
                &raw mut (*thread).slots[TcbSlot::CSpace.value()],
                source,
                &cap,
            )
        }
    }

    unsafe fn cnode_cap(source: *mut CapabilitySlot, cnode_data: u64) -> Result<RawCap> {
        // SAFETY: 源槽已经过调用者的 CSpace 查找。
        unsafe {
            let cnode = CNodeCap::checked_from(&(*source).cap)
                .ok_or(InvocationError::new(ErrorCode::IllegalOperation))?;
            let cap = if cnode_data == 0 {
                cnode.as_raw()
            } else {
                &cnode.with_guard(CapData::from(cnode_data))?
            };
            Self::derive_cap(source, cap)
        }
    }

    unsafe fn set_vspace<C: KernelConfig>(
        &mut self,
        request: &Invocation,
        thread: *mut Tcb,
    ) -> Result<()> {
        request.require(0, 1)?;
        // SAFETY: 分发已解析源槽，派生阶段校验 VSpace 已分配 ASID。
        unsafe {
            let source = request.extra[0];
            let cap = Self::vspace_cap(source)?;
            self.replace_thread_cap::<C>(
                request.thread,
                &raw mut (*thread).slots[TcbSlot::VSpace.value()],
                source,
                &cap,
            )
        }
    }

    unsafe fn vspace_cap(source: *mut CapabilitySlot) -> Result<RawCap> {
        // SAFETY: 源槽已经过调用者的 CSpace 查找。
        unsafe {
            let cap = &(*source).cap;
            if !cap.is_kind(CapabilityKind::VSpace) {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
            Self::derive_cap(source, cap)
        }
    }

    unsafe fn replace_ipc_buffer<C: KernelConfig>(
        &mut self,
        current: *mut Tcb,
        thread: *mut Tcb,
        source: *mut CapabilitySlot,
        cap: &RawCap,
        address: u64,
    ) -> Result<()> {
        // SAFETY: 目标 TCB 有效，源槽、派生能力和地址已经校验。
        unsafe {
            self.replace_thread_cap::<C>(
                current,
                &raw mut (*thread).slots[TcbSlot::IpcBuffer.value()],
                source,
                cap,
            )?;
            (*thread).ipcbuf = if address == 0 {
                ptr::null_mut()
            } else {
                FrameCap::unchecked_from(cap).ipc_buffer_at::<C>(address)
            };
            Ok(())
        }
    }

    unsafe fn buffer_cap(source: *mut CapabilitySlot, address: u64) -> Result<RawCap> {
        if address == 0 {
            return Ok(RawCap::EMPTY);
        }
        if !moa_align::is_aligned(address, IpcBuffer::ALIGN as u64) {
            return Err(InvocationError::new(ErrorCode::AlignmentError));
        }
        // SAFETY: source 已由分发解析，即便停用缓冲区也要求该附带槽存在。
        unsafe {
            let Some(frame) = FrameCap::checked_from(&(*source).cap) else {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            };
            if frame.is_device() {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
            Ok(frame.with_mapping(Mapping::NONE))
        }
    }

    unsafe fn fault_endpoint_cap(source: *mut CapabilitySlot) -> Result<RawCap> {
        // SAFETY: 验证能力类型、权限并派生后才允许进入线程内部槽。
        unsafe {
            let cap = &(*source).cap;
            if cap.is_empty() {
                return Ok(RawCap::EMPTY);
            }
            if !cap.can_call_endpoint() {
                return Err(InvocationError::argument(ErrorCode::InvalidCapability, 0));
            }
            Self::derive_cap(source, cap)
        }
    }

    unsafe fn replace_thread_cap<C: KernelConfig>(
        &mut self,
        current: *mut Tcb,
        destination: *mut CapabilitySlot,
        source: *mut CapabilitySlot,
        cap: &RawCap,
    ) -> Result<()> {
        // SAFETY: 目标为内部槽；删除旧引用后重新核对源，避免级联删除造成悬空能力。
        unsafe {
            if !(*destination).cap.is_empty() {
                self.delete_slot::<C>(current, destination)?;
            }
            if !cap.is_empty() {
                if !(*source).cap.same_kind(cap)
                    || (*source).cap.physical_address().value() != cap.physical_address().value()
                {
                    return Err(InvocationError::new(ErrorCode::IllegalOperation));
                }
                Self::insert_cap(source, destination, *cap);
            }
            Ok(())
        }
    }

    unsafe fn authorized_priority<C: KernelConfig>(authority: &RawCap, value: u64) -> Result<u8> {
        if !authority.is_kind(CapabilityKind::Tcb) {
            return Err(InvocationError::argument(ErrorCode::InvalidCapability, 0));
        }
        // SAFETY: 类型已验证，TCB 能力保活目标对象。
        let maximum = unsafe { (*authority.pointer::<C, Tcb>()).mcp };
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
            let pending = self.dequeue_scheduled(thread);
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

    unsafe fn register_range(request: &Invocation, caps: usize) -> Result<Range<u8>> {
        request.require(3, caps)?;
        // SAFETY: 消息长度涵盖起点和数量。
        let (start, count) = unsafe { (request.word(1), request.word(2)) };
        if start > UserContext::WORDS {
            return Err(InvocationError::argument(ErrorCode::InvalidArgument, 1));
        }
        if count > UserContext::WORDS - start {
            return Err(InvocationError::argument(ErrorCode::InvalidArgument, 2));
        }
        let start = arch::mask_index_for_speculation(start, UserContext::WORDS + 1);
        let count = arch::mask_index_for_speculation(count, UserContext::WORDS - start + 1);
        Ok(start.truncate()..(start + count).truncate())
    }

    unsafe fn read_registers(
        &mut self,
        request: &Invocation,
        thread: *mut Tcb,
        call: bool,
    ) -> Result<()> {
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
            let buffer = if call { Some(request.register_buffer(true)?) } else { None };
            if request.word(0) & ReadRegistersFlags::SUSPEND_SOURCE.value() != 0 {
                self.syscall.restore_registers = true;
                self.suspend_thread(thread);
            }
            if let Some(buffer) = buffer {
                let start = usize::from(range.start);
                let words = (&raw const (*thread).frame.user).cast::<u64>();
                let message = (&raw mut (*buffer).msg).cast::<u64>();
                ptr::copy_nonoverlapping(words.add(start), message.add(start), range.len());
            }
            Ok(())
        }
    }

    unsafe fn write_registers(&mut self, request: &Invocation, thread: *mut Tcb) -> Result<()> {
        // SAFETY: 先验证范围、消息长度和线程身份，再访问目标现场及请求数据。
        unsafe {
            let range = Self::register_range(request, 0)?;
            let count = range.len();
            if thread == request.thread {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
            if count != 0 {
                let buffer = request.register_buffer(false)?;
                let start = usize::from(range.start);
                let message = (&raw const (*buffer).msg).cast::<u64>();
                let words = (&raw mut (*thread).frame.user).cast::<u64>();
                ptr::copy_nonoverlapping(message.add(start), words.add(start), count);
                (*thread).sanitize_context();
            }
            if request.word(0) & WriteRegistersFlags::RESUME_TARGET.value() != 0 {
                self.syscall.restore_registers = true;
                self.resume_thread(request.thread, thread);
            }
            Ok(())
        }
    }

    unsafe fn copy_registers<C: KernelConfig>(
        &mut self,
        request: &Invocation,
        thread: *mut Tcb,
    ) -> Result<()> {
        // SAFETY: 两个 TCB 均被能力保活。范围经过校验，只在现场不重叠时复制。
        unsafe {
            let range = Self::register_range(request, 1)?;
            let cap = request.cap(0);
            if !cap.is_kind(CapabilityKind::Tcb) {
                return Err(InvocationError::argument(ErrorCode::InvalidCapability, 0));
            }
            let source = cap.pointer::<C, Tcb>();
            let flags = CopyRegistersFlags::from(request.word(0));
            self.syscall.restore_registers |= thread == request.thread;
            if flags.contains(CopyRegistersFlags::SUSPEND_SOURCE) {
                self.syscall.restore_registers |= source == request.thread;
                self.suspend_thread(source);
            }
            if source != thread && !range.is_empty() {
                let start = usize::from(range.start);
                let src = (&raw const (*source).frame.user).cast::<u64>();
                let dst = (&raw mut (*thread).frame.user).cast::<u64>();
                let count = range.len();
                if count == 1 {
                    ptr::copy_nonoverlapping(src.add(start), dst.add(start), 1);
                } else {
                    ptr::copy_nonoverlapping(src.add(start), dst.add(start), count);
                }
                (*thread).sanitize_context();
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
            if (*thread).fault.is_pending() {
                (*thread).frame.user.pc = (*thread).fault.pc;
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
            if !sc.is_null() && (*sc).refills.sporadic() && thread != current {
                (*sc).refills.unblock(self.sched.accounted_at);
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
        | TcbOp::CopyRegisters
        | TcbOp::BindNotification
        | TcbOp::UnbindNotification => false,
        TcbOp::Configure
        | TcbOp::SetCNode
        | TcbOp::SetVSpace
        | TcbOp::SetFaultEndpoint
        | TcbOp::SetTimeoutEndpoint
        | TcbOp::SetDebugEndpoint => true,
    }
}
