// SPDX-License-Identifier: Apache-2.0
//! 每线程断点、单步状态和软件断点的代码页引用。

use core::{ptr, slice};

use moa_boot::USER_STACK_TOP;
use moa_uapi::{BreakpointAccess, BreakpointType, CapRights, DebugContextOp, ErrorCode};

use super::{Capability, CapabilityKind, CapabilitySlot, Tcb, TcbSlot};
use crate::arch;
use crate::config::KernelConfig;
use crate::kernel::KernelState;
use crate::syscall::{Invocation, InvocationError};

const STEP_SLOT: usize = 32;
const SOFTWARE_START: usize = STEP_SLOT + 1;
pub(crate) const SOFTWARE_SLOTS: usize = 32;
const ID_SLOTS: u64 = 128;
const SOFTWARE_BRK_IMM: u16 = 0xf000;
const SOFTWARE_BRK: u32 = 0xd420_0000 | ((SOFTWARE_BRK_IMM as u32) << 5);

#[repr(C)]
#[derive(Debug, Default)]
pub(crate) struct DebugSlot {
    pub(crate) value: u64,
    pub(crate) control: u64,
    pub(crate) id: u64,
}

/// pin 位于起始处。派生链可单独撤销它，且原 Frame 回收前必须先清理它。
#[repr(C)]
#[derive(Debug)]
pub(crate) struct SoftwareBreakpoint {
    pin: CapabilitySlot,
    owner: *mut DebugContext,
    instruction: *mut u32,
    address: u64,
    vspace: u64,
    id: u64,
    original: u32,
}

impl SoftwareBreakpoint {
    pub(crate) const EMPTY: Self = Self {
        pin: CapabilitySlot::new(Capability::NULL),
        owner: ptr::null_mut(),
        instruction: ptr::null_mut(),
        address: 0,
        vspace: 0,
        id: 0,
        original: 0,
    };
}

/// 对象尾部依次存储本核实现的硬件断点和观察点槽。
#[repr(C)]
#[derive(Debug)]
pub(crate) struct DebugContext {
    pub(crate) slots: &'static mut [DebugSlot],
    bound: *mut Tcb,
    pub(crate) single_step: u64,
    pub(crate) step_id: u64,
    pub(crate) active: u32,
    id_base: u64,
}

impl DebugContext {
    pub(crate) const fn bytes(count: usize) -> usize {
        size_of::<Self>() + count * size_of::<DebugSlot>()
    }

    pub(super) const unsafe fn init(address: *mut Self, bytes: usize) {
        let count = (bytes - size_of::<Self>()) / size_of::<DebugSlot>();
        // SAFETY: Retype 为头部和 count 个槽分配了对齐且已清零的连续私有内存。
        unsafe {
            let slots = slice::from_raw_parts_mut(address.add(1).cast::<DebugSlot>(), count);
            address.write(Self {
                slots,
                bound: ptr::null_mut(),
                single_step: 0,
                step_id: 0,
                active: 0,
                id_base: 0,
            });
        }
    }

    fn allocate_id(&mut self, index: usize) -> Result<u64, InvocationError> {
        self.id_base = self
            .id_base
            .checked_add(ID_SLOTS)
            .ok_or(InvocationError::new(ErrorCode::ResourceBusy))?;
        Ok(self.id_base | index as u64)
    }

    fn set_hardware(
        &mut self,
        breaks: usize,
        kind: BreakpointType,
        address: u64,
        size: u64,
        access: u64,
    ) -> Result<u64, InvocationError> {
        if address >= USER_STACK_TOP {
            return Err(InvocationError::argument(ErrorCode::InvalidArgument, 1));
        }
        let (range, value, control) = if kind == BreakpointType::Instruction {
            if !moa_align::is_aligned(address, 4) {
                return Err(InvocationError::new(ErrorCode::AlignmentError));
            }
            (0..breaks, address, 1 | (2 << 1) | (15 << 5))
        } else {
            if !matches!(size, 1 | 2 | 4 | 8) {
                return Err(InvocationError::argument(ErrorCode::InvalidArgument, 2));
            }
            if BreakpointAccess::try_from(access).is_none() {
                return Err(InvocationError::argument(ErrorCode::InvalidArgument, 3));
            }
            if !moa_align::is_aligned(address, size) {
                return Err(InvocationError::new(ErrorCode::AlignmentError));
            }
            let byte_select = ((1 << size) - 1) << (address & 7);
            let control = 1 | (2 << 1) | ((access + 1) << 3) | (byte_select << 5);
            (breaks..self.slots.len(), moa_align::align_down(address, 8), control)
        };
        let index = range
            .into_iter()
            .find(|&index| self.slots[index].id == 0)
            .ok_or(InvocationError::new(ErrorCode::ResourceBusy))?;
        let id = self.allocate_id(index)?;
        self.slots[index] = DebugSlot { value, control, id };
        self.active |= 1 << index;
        Ok(id)
    }

    fn write_breakpoint(&self, index: usize, breaks: usize, words: &mut [u64; 5]) {
        *words = match index {
            STEP_SLOT => [
                BreakpointType::SingleStep.value(),
                self.single_step,
                0,
                0,
                u64::from(self.single_step != 0),
            ],
            _ if index < breaks => {
                [BreakpointType::Instruction.value(), self.slots[index].value, 0, 0, 1]
            },
            _ => {
                let control = self.slots[index].control;
                let mask = (control >> 5) & 255;
                [
                    BreakpointType::Data.value(),
                    self.slots[index].value + u64::from(mask.trailing_zeros()),
                    u64::from(mask.count_ones()),
                    ((control >> 3) & 3) - 1,
                    1,
                ]
            },
        };
    }
}

impl KernelState {
    fn breakpoint_index(&self, context: &DebugContext, id: u64) -> Result<usize, InvocationError> {
        let index = (id % ID_SLOTS) as usize;
        let live_id = match index {
            STEP_SLOT => context.step_id,
            SOFTWARE_START.. => self
                .software_breakpoints
                .get(index - SOFTWARE_START)
                .filter(|patch| ptr::eq(patch.owner, context))
                .map_or(0, |patch| patch.id),
            _ => context.slots.get(index).map_or(0, |slot| slot.id),
        };
        if id == 0 || id != live_id {
            return Err(InvocationError::argument(ErrorCode::InvalidArgument, 0));
        }
        Ok(index)
    }

    pub(crate) fn software_breakpoint_id<const RAM_BASE: u64>(
        &self,
        address: u64,
        thread: &Tcb,
        esr: u64,
    ) -> u64 {
        if esr & u64::from(u16::MAX) != u64::from(SOFTWARE_BRK_IMM) {
            return 0;
        }
        let vspace = thread.cap(TcbSlot::VSpace);
        self.software_breakpoints
            .iter()
            .find(|patch| {
                patch.id != 0
                    && patch.address == address
                    && patch.vspace == vspace.address()
                    && patch.owner == thread.debug
                    && self.debug_code_matches::<RAM_BASE>(vspace, address, patch.instruction)
            })
            .map_or(0, |patch| patch.id)
    }

    pub(super) unsafe fn restore_debug_patch<C: KernelConfig>(pin: *mut CapabilitySlot) {
        // SAFETY: 内部能力槽位于 SoftwareBreakpoint 起始处，且保活目标 Frame。
        unsafe {
            let patch = &mut *pin.cast::<SoftwareBreakpoint>();
            if patch.instruction.read_volatile() == SOFTWARE_BRK {
                patch.instruction.write_volatile(patch.original);
                arch::sync_debug_instruction::<C>(patch.instruction as u64);
            }
            patch.id = 0;
        }
    }

    pub(super) unsafe fn clear_software_breakpoints<C: KernelConfig>(
        &mut self,
        context: *mut DebugContext,
    ) {
        // SAFETY: 上下文尚存活，各非空槽对应一个有效的内部 Frame 引用。
        unsafe {
            for patch in &mut self.software_breakpoints {
                if patch.id != 0 && patch.owner == context {
                    let pin = ptr::from_mut(patch).cast::<CapabilitySlot>();
                    Self::restore_debug_patch::<C>(pin);
                    Self::empty_slot(pin);
                }
            }
        }
    }

    pub(super) unsafe fn detach_debug<C: KernelConfig>(
        &mut self,
        current: *mut Tcb,
        context: *mut DebugContext,
    ) {
        // SAFETY: 对象和已绑定的线程由本核保活，双方的链接在同一入口清除。
        unsafe {
            self.clear_software_breakpoints::<C>(context);
            let thread = (*context).bound;
            if !thread.is_null() {
                (*thread).debug = ptr::null_mut();
                (*thread).frame.set_single_step(false);
                (*context).bound = ptr::null_mut();
                self.syscall.restore_registers |= thread == current;
            }
        }
    }

    unsafe fn set_software_breakpoint<C: KernelConfig, const RAM_BASE: u64>(
        &mut self,
        state: &mut DebugContext,
        request: &Invocation,
        address: u64,
    ) -> Result<u64, InvocationError> {
        request.require(2, 1)?;
        if !moa_align::is_aligned(address, 4) {
            return Err(InvocationError::new(ErrorCode::AlignmentError));
        }
        if address >= USER_STACK_TOP {
            return Err(InvocationError::argument(ErrorCode::InvalidArgument, 1));
        }
        // SAFETY: 已绑定的 TCB 和附带能力均保活。目标代码必须位于本核的私有 Frame。
        unsafe {
            let thread =
                state.bound.as_ref().ok_or(InvocationError::new(ErrorCode::IllegalOperation))?;
            let vspace = thread.cap(TcbSlot::VSpace);
            let frame = request.cap(0);
            let instruction = self.debug_instruction::<RAM_BASE>(vspace, frame, address)?;
            let original = instruction.read_volatile();
            if original == SOFTWARE_BRK
                || self
                    .software_breakpoints
                    .iter()
                    .any(|patch| patch.id != 0 && patch.instruction == instruction)
            {
                return Err(InvocationError::new(ErrorCode::ResourceBusy));
            }
            let index = self
                .software_breakpoints
                .iter()
                .position(|patch| patch.id == 0)
                .ok_or(InvocationError::new(ErrorCode::ResourceBusy))?;
            let id = state.allocate_id(SOFTWARE_START + index)?;
            let owner = ptr::from_mut(state);
            let patch = &mut self.software_breakpoints[index];
            patch.owner = owner;
            patch.instruction = instruction;
            patch.address = address;
            patch.vspace = vspace.address();
            patch.id = id;
            patch.original = original;
            // 先保活 Frame，再提交代码改动。撤销派生引用时会先恢复原指令。
            let pin = Capability::new(
                CapabilityKind::DebugPatch,
                frame.address(),
                0,
                CapRights::NONE,
                0,
                false,
            );
            let dest = ptr::from_mut(patch).cast::<CapabilitySlot>();
            Self::insert_cap(request.extra[0], dest, pin);
            instruction.write_volatile(SOFTWARE_BRK);
            arch::sync_debug_instruction::<C>(instruction as u64);
            Ok(id)
        }
    }

    unsafe fn set_breakpoint<C: KernelConfig, const RAM_BASE: u64>(
        &mut self,
        state: &mut DebugContext,
        request: &Invocation,
        breaks: usize,
    ) -> Result<u64, InvocationError> {
        // SAFETY: 调用描述符及其消息字和附带能力经分发器保活。
        unsafe {
            request.require(2, 0)?;
            let kind = BreakpointType::try_from(request.word(0))
                .ok_or(InvocationError::argument(ErrorCode::InvalidArgument, 0))?;
            let argument = request.word(1);
            match kind {
                BreakpointType::Instruction => state.set_hardware(breaks, kind, argument, 0, 0),
                BreakpointType::Data => {
                    request.require(4, 0)?;
                    state.set_hardware(breaks, kind, argument, request.word(2), request.word(3))
                },
                BreakpointType::SingleStep => {
                    if argument == 0 {
                        return Err(InvocationError::argument(ErrorCode::InvalidArgument, 1));
                    }
                    if state.step_id == 0 {
                        state.step_id = state.allocate_id(STEP_SLOT)?;
                    }
                    state.single_step = argument;
                    Ok(state.step_id)
                },
                BreakpointType::SoftwareBreakRequest => {
                    self.set_software_breakpoint::<C, RAM_BASE>(state, request, argument)
                },
            }
        }
    }

    pub(crate) unsafe fn invoke_debug<C: KernelConfig, const RAM_BASE: u64>(
        &mut self,
        request: &Invocation,
    ) -> Result<(), InvocationError> {
        let illegal = InvocationError::new(ErrorCode::IllegalOperation);
        let op = DebugContextOp::try_from(request.label).ok_or(illegal)?;
        let breaks = usize::from(self.context.debug.slot_counts.breakpoint_count);
        // SAFETY: 分发器和能力派生链保活调试对象，绑定期间目标线程由本核独占。
        unsafe {
            let context = (*request.slot).cap.pointer::<DebugContext>();
            let state = &mut *context;
            match op {
                DebugContextOp::Bind => {
                    request.require(0, 1)?;
                    let cap = request.cap(0);
                    if cap.kind() != CapabilityKind::Tcb {
                        return Err(InvocationError::argument(ErrorCode::InvalidCapability, 1));
                    }
                    let thread = cap.pointer::<Tcb>();
                    if !state.bound.is_null() || !(*thread).debug.is_null() {
                        return Err(illegal);
                    }
                    state.bound = thread;
                    (*thread).debug = context;
                },
                DebugContextOp::Unbind => {
                    if state.bound.is_null() {
                        return Err(illegal);
                    }
                    self.detach_debug::<C>(request.thread, context);
                    return Ok(());
                },
                DebugContextOp::SetBreakpoint => {
                    let id = self.set_breakpoint::<C, RAM_BASE>(state, request, breaks)?;
                    self.syscall.result[0] = id;
                    self.syscall.result_len = 1;
                },
                DebugContextOp::GetBreakpoint => {
                    request.require(1, 0)?;
                    let index = self.breakpoint_index(state, request.word(0))?;
                    if index >= SOFTWARE_START {
                        let address = self.software_breakpoints[index - SOFTWARE_START].address;
                        self.syscall.result =
                            [BreakpointType::SoftwareBreakRequest.value(), address, 0, 0, 1];
                    } else {
                        state.write_breakpoint(index, breaks, &mut self.syscall.result);
                    }
                    self.syscall.result_len = 5;
                    return Ok(());
                },
                DebugContextOp::UnsetBreakpoint => {
                    request.require(1, 0)?;
                    let index = self.breakpoint_index(state, request.word(0))?;
                    match index {
                        STEP_SLOT => {
                            state.single_step = 0;
                            state.step_id = 0;
                        },
                        SOFTWARE_START.. => {
                            let patch = &mut self.software_breakpoints[index - SOFTWARE_START];
                            let pin = ptr::from_mut(patch).cast::<CapabilitySlot>();
                            Self::restore_debug_patch::<C>(pin);
                            Self::empty_slot(pin);
                        },
                        _ => {
                            state.active &= !(1 << index);
                            state.slots[index] = DebugSlot::default();
                        },
                    }
                },
            }
            if let Some(thread) = state.bound.as_mut() {
                thread.frame.set_single_step(state.single_step != 0);
                self.syscall.restore_registers |= ptr::eq(thread, request.thread);
            }
            Ok(())
        }
    }
}
