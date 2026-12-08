// SPDX-License-Identifier: Apache-2.0
//! 每线程断点和单步状态。

use core::{ptr, slice};

use moa_boot::USER_STACK_TOP;
use moa_uapi::{BreakpointAccess, BreakpointType, DebugContextOp, ErrorCode};

use super::Tcb;
use crate::kernel::{Cap, CapabilityKind, KernelState};
use crate::syscall::{Invocation, InvocationError, Result};

const STEP_SLOT: usize = 32;
const ID_SLOTS: u64 = 128;

#[repr(C)]
#[derive(Debug, Default)]
pub(crate) struct DebugSlot {
    pub(crate) value: u64,
    pub(crate) control: u64,
    pub(crate) id: u64,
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
            STEP_SLOT => self.step_id,
            _ => self.slots.get(index).map_or(0, |slot| slot.id),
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

    unsafe fn set_breakpoint(&mut self, request: &Invocation, breaks: usize) -> Result<u64> {
        // SAFETY: 分发器保活调用线程，读取前已检查消息字数。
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
                    if self.step_id == 0 {
                        self.step_id = self.allocate_id(STEP_SLOT)?;
                    }
                    self.single_step = argument;
                    Ok(self.step_id)
                },
            }
        }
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

pub(crate) type DebugContextCap = Cap<{ CapabilityKind::DebugContext }>;

impl DebugContextCap {
    #[inline(always)]
    pub(crate) const fn context(&self) -> *mut DebugContext {
        self.as_raw().pointer()
    }
}

impl KernelState {
    pub(crate) unsafe fn detach_debug(&mut self, current: *mut Tcb, context: *mut DebugContext) {
        // SAFETY: 对象和已绑定的线程由本核保活，双方的链接在同一入口清除。
        unsafe {
            let thread = (*context).bound;
            if !thread.is_null() {
                (*thread).debug = ptr::null_mut();
                (*thread).frame.set_single_step(false);
                (*context).bound = ptr::null_mut();
                self.syscall.restore_registers |= thread == current;
            }
        }
    }

    pub(crate) unsafe fn invoke_debug(&mut self, request: &Invocation) -> Result<()> {
        let illegal = InvocationError::new(ErrorCode::IllegalOperation);
        let op = DebugContextOp::try_from(request.label).ok_or(illegal)?;
        let breaks = usize::from(self.context.debug.slot_counts.breakpoint_count);
        // SAFETY: 分发器和能力派生链保活调试对象，绑定期间目标线程由本核独占。
        unsafe {
            let context = DebugContextCap::unchecked_from(&(*request.slot).cap).context();
            let state = &mut *context;
            match op {
                DebugContextOp::Bind => {
                    request.require(0, 1)?;
                    let cap = request.cap(0);
                    if !cap.is_kind(CapabilityKind::Tcb) {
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
                    self.detach_debug(request.thread, context);
                    return Ok(());
                },
                DebugContextOp::SetBreakpoint => {
                    let id = state.set_breakpoint(request, breaks)?;
                    self.syscall.result[0] = id;
                    self.syscall.result_len = 1;
                },
                DebugContextOp::GetBreakpoint => {
                    request.require(1, 0)?;
                    let index = state.breakpoint_index(request.word(0))?;
                    state.write_breakpoint(index, breaks, &mut self.syscall.result);
                    self.syscall.result_len = 5;
                    return Ok(());
                },
                DebugContextOp::UnsetBreakpoint => {
                    request.require(1, 0)?;
                    let index = state.breakpoint_index(request.word(0))?;
                    if index == STEP_SLOT {
                        state.single_step = 0;
                        state.step_id = 0;
                    } else {
                        state.active &= !(1 << index);
                        state.slots[index] = DebugSlot::default();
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
