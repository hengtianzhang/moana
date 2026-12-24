// SPDX-License-Identifier: Apache-2.0
//! Thread control, register transfer, and lifecycle of capability slots within a thread.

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
    /// Thread's kernel execution state.
    pub(crate) enum ThreadState: u64, start = 0, step = 1 {
        /// Can participate in scheduling, but must still check SC budget.
        Runnable,
        /// Explicit stop or no recoverable call relationship.
        Inactive,
        /// Blocked on the Endpoint's send queue, waiting for the receiver.
        WaitSend,
        /// Blocking on the Endpoint's receive queue, waiting for the sender.
        WaitRecv,
        /// Blocked in the Notification wait queue, waiting for a signal.
        WaitNtfn,
        /// Request has been delivered, waiting for the established Reply relationship to complete.
        WaitReply,
    }
}

repr_enum! {
    /// Index of the TCB's internal capability slot within a contiguous array of slots.
    pub(crate) enum TcbSlot: usize, start = 0, step = 1 {
        CSpace,
        VSpace,
        IpcBuffer,
        FaultEndpoint,
        TimeoutEndpoint,
        DebugEndpoint,
    }
}

/// Thread object, context, and capability are embedded directly within the object.
///
/// The fast path accesses only the required fields, avoiding copying the entire context into the
/// request object.
/// The original link is exclusively maintained by the kernel, and the object must remain
/// address-stable until the last capability is deleted.
#[repr(C)]
#[derive(Debug)]
pub(crate) struct Tcb {
    // Execute context.
    pub(crate) frame: TrapFrame,
    pub(crate) fp: *mut FpContext,
    pub(crate) fp_used: bool,

    // Scheduling and budgeting.
    pub(crate) state: ThreadState,
    pub(crate) sc: *mut SchedContext,
    pub(crate) priority: u8,
    pub(crate) mcp: u8,
    pub(crate) domain: u8,
    /// The thread belongs to the ready queue or to a ring of threads waiting
    /// for the same refill time.
    pub(crate) queued: bool,
    /// Height of the budget release tree node. Zero indicates that the current
    /// thread is not the group leader.
    pub(crate) release_height: u8,
    pub(crate) yield_reply: bool,
    pub(crate) ready_links: ThreadLinks,
    pub(crate) release_children: [*mut Self; 2],
    /// Zero means ready immediately. A value beyond this core's release time means the
    /// thread still awaits a refill.
    pub(crate) release_at: Tick,
    pub(crate) yield_to: *mut SchedContext,

    // IPC waiting and replying.
    pub(crate) notification: *mut Notification,
    pub(crate) reply: *mut Reply,
    /// Current wait queue. The pointer to the sending thread is obtained from
    /// `Endpoint::wait_queue` of the full endpoint.
    pub(crate) wait_queue: *mut WaitQueue,
    pub(crate) wait_links: ThreadLinks,

    // Internal capability slot and IPC buffer.
    pub(crate) slots: [CapabilitySlot; TcbSlot::ALL.len()],
    /// Kernel linear address calculated at binding time. Permission check on the buffer slot must
    /// be performed prior to usage.
    pub(crate) ipcbuf: *mut IpcBuffer,

    // Block-issued send with badge index of the send queue.
    pub(crate) pending_send: PendingSend,
    // Senders of the same badge form a ring ordered by endpoint, with the ring head also serving as
    // a tree node for badge-bit lookup.
    pub(crate) badge_links: ThreadLinks,
    pub(super) badge_children: [*mut Self; 2],

    // Failures and debugging.
    pub(crate) fault: FaultState,
    pub(crate) debug: *mut DebugContext,
    pub(crate) pmu: *mut PmuContext,

    pub(super) retype: RetypeProgress,
    pub(crate) cache_progress: CacheProgress,
}

impl Tcb {
    /// Construct a stopped thread without granting capability, budget, or address space.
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

    /// Specify the user context according to the target thread's debugging state.
    ///
    /// # Safety
    ///
    /// The bound debug context must remain valid and be maintained by this core.
    pub(crate) unsafe fn sanitize_context(&mut self) {
        // SAFETY: The caller keeps the debug context alive. A null pointer means no binding.
        let single_step = unsafe { self.debug.as_ref() }.is_some_and(|d| d.step.remaining != 0);
        self.frame.sanitize_spsr(single_step);
        self.cache_progress.cancel_if_redirected(&self.frame);
    }

    /// Read the pointer to the current TCB of this core. A null pointer indicates that no thread
    /// has been selected.
    #[inline(always)]
    pub(crate) fn current() -> *mut Self {
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                let tcb: *mut Self;
                // SAFETY: The kernel reads the thread pointer for this core at EL1.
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

    /// Set the pointer to the current TCB for this core. Passing a null pointer
    /// clears the current thread.
    ///
    /// # Safety
    ///
    /// Exceptions must be masked upon entry. The selected TCB must be exclusively held and its
    /// address must remain stable on this core until the thread re-enters the kernel and is
    /// context-switched out. A valid EL0 context must be prepared prior to returning to user space.
    #[inline(always)]
    pub(crate) unsafe fn set_current(tcb: *mut Self) {
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                // SAFETY: The caller guarantees exclusive thread selection and
                // target TCB for this core.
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

/// A capability pointing to an initialized thread control block.
pub(crate) type TcbCap = Cap<{ CapabilityKind::Tcb }>;

impl TcbCap {
    /// Create a capability to control a specified thread.
    ///
    /// # Safety
    ///
    /// The physical address must point to an initialized TCB kept alive by this core.
    pub(crate) const unsafe fn new_tcb(physical: PhysAddr) -> Self {
        // SAFETY: The caller guarantees that the thread control block has been initialized and is
        // held by this core.
        unsafe { Self::new_with_rights_phys(CapRights::ALL, physical) }
    }

    /// # Safety
    ///
    /// The address must point to an aligned, zeroed, and exclusively owned
    /// by this core TCB storage.
    pub(super) const unsafe fn retype<C: KernelConfig>(physical: PhysAddr) -> Self {
        // SAFETY: Retype zeroed storage. Capability is published after enumeration initialization.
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
    /// Unbind the thread, and hand over the capability slot deletion process to gradually
    /// clear the internal slots.
    pub(crate) unsafe fn finalise_tcb<C: KernelConfig>(
        &mut self,
        current: *mut Tcb,
        cap: &RawCap,
    ) -> RawCap {
        // SAFETY: The last TCB capability still keeps the thread and its
        // internal capability slots alive.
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
        // SAFETY: Guarantees destination is a live TCB. Method validates input before writing.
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
        // SAFETY: First, read all parameters and verify the source capability. Then replace the
        // internal capability and entry context of the suspended thread.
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
        // SAFETY: Distribute parsed source slots, using a separately derived capability for
        // internal CSpace slots.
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
        // SAFETY: The source slot has been looked up in the caller's CSpace.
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
        // SAFETY: Distribute parsed source slots, during derivation phase validate
        // VSpace has allocated ASID.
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
        // SAFETY: The source slot has been looked up in the caller's CSpace.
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
        // SAFETY: Target TCB is valid, source slot, derived capability, and
        // address have been verified.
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
        // SAFETY: The source has been parsed by the distributor, and even if the buffer is
        // disabled, the associated slot must still exist.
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
        // SAFETY: Validation of capability type, permissions, and derivation is required before
        // entry into the thread's internal slot.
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
        // SAFETY: Target is internal slot. Verify source after removing old reference to prevent
        // cascading deletion and dangling capability.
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
        // SAFETY: The type is verified. The TCB capability keeps the target object alive.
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
        // SAFETY: Must remove from the queue using the old priority index
        // before changing the priority.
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
        // SAFETY: Message length includes both the start and the count.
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
        // SAFETY: Dispatch keeps the request and target thread alive. Check the message header
        // length when validating the range.
        unsafe {
            let range = Self::register_range(request, 0)?;
            if thread == request.thread {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
            if range.is_empty() {
                return Err(InvocationError::argument(ErrorCode::InvalidArgument, 2));
            }
            // A unidirectional send can suspend the target. Only a Call delivers the read result.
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
        // SAFETY: First verify the range, message length, and thread identity, then access the
        // target context and request data.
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
        // SAFETY: Capabilities keep both TCBs alive. The range is valid and copying occurs only
        // when the contexts do not overlap.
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
        // SAFETY: First disable IPC and scheduling links, then publish the stopped state.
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
        // SAFETY: Do not restart running threads. Upon unblocking, reexecute the
        // corresponding user command.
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

// The caller's hardware context is modified, or an internal capability replacement may cascade the
// deletion of objects, requiring full context restoration.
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
