// SPDX-License-Identifier: Apache-2.0
//! Per-thread breakpoint and step state.

use core::{ptr, slice};

use moa_boot::USER_STACK_TOP;
use moa_uapi::{BreakpointAccess, BreakpointSize, BreakpointType, DebugContextOp, ErrorCode};

use super::Tcb;
use crate::arch::{self, DebugControl, INSTRUCTION_BYTES};
use crate::config::KernelConfig;
use crate::kernel::{Cap, CapabilityKind, KernelState};
use crate::syscall::{Invocation, InvocationError, Result};

const STEP_SLOT: usize = 32;
const ID_SLOTS: u64 = 128;

/// Register value and user-visible ID for a hardware breakpoint or watchpoint.
#[repr(C)]
#[derive(Debug, Default)]
pub(crate) struct HardwareDebugSlot {
    /// Instruction address or watchpoint base address aligned to 8-byte boundaries.
    pub(crate) address: u64,
    pub(crate) control: DebugControl,
    pub(crate) id: u64,
}

#[repr(C)]
#[derive(Debug)]
pub(crate) struct SingleStepState {
    pub(crate) remaining: u64,
    /// After step count exhaustion, queries via this ID are still possible.
    pub(crate) id: u64,
}

impl SingleStepState {
    const EMPTY: Self = Self { remaining: 0, id: 0 };
}

/// The object's tail stores hardware breakpoint and watchpoint slots implemented by this core.
#[repr(C)]
#[derive(Debug)]
pub(crate) struct DebugContext {
    hardware_slots: &'static mut [HardwareDebugSlot],
    /// The i-th entry corresponds to the i-th item in the hardware slot table.
    enabled_slots: u32,
    /// Slots written to since the last load, including those re-set at the
    /// same location after deletion.
    pub(crate) dirty_slots: u32,
    bound_thread: *mut Tcb,
    pub(crate) step: SingleStepState,
    id_base: u64,
}

impl DebugContext {
    pub(crate) const fn bytes(count: usize) -> usize {
        size_of::<Self>() + count * size_of::<HardwareDebugSlot>()
    }

    #[inline(always)]
    pub(crate) const fn enabled_slots(&self) -> u32 {
        self.enabled_slots
    }

    #[inline(always)]
    pub(crate) const fn hardware_slot(&self, index: usize) -> &HardwareDebugSlot {
        &self.hardware_slots[index]
    }

    /// Find the first enabled slot that matches the criteria by slot number. Return
    /// zero if no match is found.
    #[inline(always)]
    pub(crate) fn matching_id(
        &self,
        mask: u32,
        mut matches: impl FnMut(&HardwareDebugSlot) -> bool,
    ) -> u64 {
        let mut slots = self.enabled_slots & mask;
        while slots != 0 {
            let index = slots.trailing_zeros() as usize;
            slots &= slots - 1;
            // SAFETY: set_hardware only clears the slots actually allocated
            // at the tail of this object.
            let slot = unsafe { self.hardware_slots.get_unchecked(index) };
            if matches(slot) {
                return slot.id;
            }
        }
        0
    }

    pub(super) const unsafe fn init(address: *mut Self, bytes: usize) {
        let count = (bytes - size_of::<Self>()) / size_of::<HardwareDebugSlot>();
        // SAFETY: Retype clears exclusive storage. The slice reference's head can
        // only be read after write.
        unsafe {
            let hardware_slots =
                slice::from_raw_parts_mut(address.add(1).cast::<HardwareDebugSlot>(), count);
            (&raw mut (*address).hardware_slots).write(hardware_slots);
        }
    }

    fn allocate_id(&mut self, index: usize) -> Result<u64> {
        self.id_base = self
            .id_base
            .checked_add(ID_SLOTS)
            .ok_or(InvocationError::new(ErrorCode::ResourceBusy))?;
        Ok(self.id_base | index as u64)
    }

    fn breakpoint_index(&self, id: u64) -> Result<usize> {
        let index = (id % ID_SLOTS) as usize;
        let live_id = match index {
            STEP_SLOT => self.step.id,
            _ => self.hardware_slots.get(index).map_or(0, |slot| slot.id),
        };
        if id == 0 || id != live_id {
            return Err(InvocationError::argument(ErrorCode::InvalidArgument, 0));
        }
        Ok(index)
    }

    fn set_hardware(
        &mut self,
        breaks: usize,
        kind: BreakpointType,
        address: u64,
        size: u64,
        access: u64,
    ) -> Result<u64> {
        if address >= USER_STACK_TOP {
            return Err(InvocationError::argument(ErrorCode::InvalidArgument, 1));
        }
        let (range, address, control) = if kind == BreakpointType::Instruction {
            if !moa_align::is_aligned(address, INSTRUCTION_BYTES) {
                return Err(InvocationError::new(ErrorCode::AlignmentError));
            }
            (0..breaks, address, DebugControl::INSTRUCTION_BREAKPOINT)
        } else {
            let size = BreakpointSize::from_bytes(size)
                .ok_or(InvocationError::argument(ErrorCode::InvalidArgument, 2))?;
            let access = BreakpointAccess::try_from(access)
                .ok_or(InvocationError::argument(ErrorCode::InvalidArgument, 3))?;
            if !moa_align::is_aligned(address, size.value()) {
                return Err(InvocationError::new(ErrorCode::AlignmentError));
            }
            let control = DebugControl::watchpoint(address, size, access);
            (breaks..self.hardware_slots.len(), arch::watchpoint_base(address), control)
        };
        let index = range
            .into_iter()
            .find(|&index| self.hardware_slots[index].id == 0)
            .ok_or(InvocationError::new(ErrorCode::ResourceBusy))?;
        let id = self.allocate_id(index)?;
        self.hardware_slots[index] = HardwareDebugSlot { address, control, id };
        let bit = 1 << index;
        self.enabled_slots |= bit;
        self.dirty_slots |= bit;
        Ok(id)
    }

    unsafe fn set_breakpoint(&mut self, request: &Invocation, breaks: usize) -> Result<u64> {
        // SAFETY: The dispatcher keeps the calling thread alive. The message length
        // was checked before the read.
        unsafe {
            request.require(2, 0)?;
            let kind = BreakpointType::try_from(request.word(0))
                .ok_or(InvocationError::argument(ErrorCode::InvalidArgument, 0))?;
            let argument = request.word(1);
            match kind {
                BreakpointType::Instruction => self.set_hardware(breaks, kind, argument, 0, 0),
                BreakpointType::Data => {
                    request.require(4, 0)?;
                    self.set_hardware(breaks, kind, argument, request.word(2), request.word(3))
                },
                BreakpointType::SingleStep => {
                    if argument == 0 {
                        return Err(InvocationError::argument(ErrorCode::InvalidArgument, 1));
                    }
                    if self.step.id == 0 {
                        self.step.id = self.allocate_id(STEP_SLOT)?;
                    }
                    self.step.remaining = argument;
                    Ok(self.step.id)
                },
            }
        }
    }

    fn write_breakpoint(&self, index: usize, breaks: usize, words: &mut [u64; 5]) {
        *words = match index {
            STEP_SLOT => [
                BreakpointType::SingleStep.value(),
                self.step.remaining,
                0,
                0,
                u64::from(self.step.remaining != 0),
            ],
            _ if index < breaks => {
                [BreakpointType::Instruction.value(), self.hardware_slot(index).address, 0, 0, 1]
            },
            _ => {
                let slot = self.hardware_slot(index);
                let control = slot.control;
                let mask = control.watchpoint_byte_mask();
                [
                    BreakpointType::Data.value(),
                    slot.address + u64::from(mask.trailing_zeros()),
                    u64::from(mask.count_ones()),
                    control.watchpoint_access_value(),
                    1,
                ]
            },
        };
    }
}

pub(crate) type DebugContextCap = Cap<{ CapabilityKind::DebugContext }>;

impl DebugContextCap {
    #[inline(always)]
    pub(crate) const fn context<C: KernelConfig>(&self) -> *mut DebugContext {
        self.as_raw().pointer::<C, _>()
    }
}

impl KernelState {
    /// Unbind a bound thread. Return whether the binding was actually unbound.
    pub(crate) unsafe fn detach_debug(
        &mut self,
        current: *mut Tcb,
        context: *mut DebugContext,
    ) -> bool {
        // SAFETY: This core keeps the object and bound thread alive. Both links are cleared in the
        // same kernel entry.
        unsafe {
            let Some(thread) = (*context).bound_thread.as_mut() else { return false };
            self.context.debug.forget(context);
            thread.debug = ptr::null_mut();
            thread.frame.set_single_step(false);
            (*context).bound_thread = ptr::null_mut();
            self.syscall.restore_registers |= ptr::eq(thread, current);
            true
        }
    }

    pub(crate) unsafe fn invoke_debug<C: KernelConfig>(
        &mut self,
        request: &Invocation,
    ) -> Result<()> {
        let illegal = InvocationError::new(ErrorCode::IllegalOperation);
        let op = DebugContextOp::try_from(request.label).ok_or(illegal)?;
        let breaks = usize::from(self.context.debug.slot_counts.breakpoint_count);
        // SAFETY: The dispatcher and derivation chain keep the debug object alive. This core
        // exclusively owns the target thread during binding.
        unsafe {
            let context = DebugContextCap::unchecked_from(&(*request.slot).cap).context::<C>();
            let state = &mut *context;
            let sync_inactive_step = match op {
                DebugContextOp::Bind => {
                    request.require(0, 1)?;
                    let cap = request.cap(0);
                    if !cap.is_kind(CapabilityKind::Tcb) {
                        return Err(InvocationError::argument(ErrorCode::InvalidCapability, 1));
                    }
                    let thread = cap.pointer::<C, Tcb>();
                    if !state.bound_thread.is_null() || !(*thread).debug.is_null() {
                        return Err(illegal);
                    }
                    state.bound_thread = thread;
                    (*thread).debug = context;
                    true
                },
                DebugContextOp::Unbind => {
                    if !self.detach_debug(request.thread, context) {
                        return Err(illegal);
                    }
                    return Ok(());
                },
                DebugContextOp::SetBreakpoint => {
                    let id = state.set_breakpoint(request, breaks)?;
                    self.syscall.set_word_reply(id);
                    false
                },
                DebugContextOp::GetBreakpoint => {
                    request.require(1, 0)?;
                    let index = state.breakpoint_index(request.word(0))?;
                    state.write_breakpoint(index, breaks, self.syscall.five_word_reply());
                    return Ok(());
                },
                DebugContextOp::UnsetBreakpoint => {
                    request.require(1, 0)?;
                    let index = state.breakpoint_index(request.word(0))?;
                    if index == STEP_SLOT {
                        state.step = SingleStepState::EMPTY;
                        true
                    } else {
                        state.enabled_slots &= !(1 << index);
                        state.hardware_slots[index] = HardwareDebugSlot::default();
                        false
                    }
                },
            };
            // Before the system call returns during single-stepping, the SPSR.SS
            // must still be synchronized.
            let stepping = state.step.remaining != 0;
            let sync_step = stepping || sync_inactive_step;
            if sync_step && let Some(thread) = state.bound_thread.as_mut() {
                thread.frame.set_single_step(stepping);
            }
            if state.bound_thread == request.thread {
                if sync_step {
                    self.syscall.restore_registers = true;
                } else {
                    // Synchronize in-place only when modifying hardware slots. System calls can
                    // still return quickly to the original thread.
                    self.context.debug.restore(request.thread);
                }
            }
            Ok(())
        }
    }
}
