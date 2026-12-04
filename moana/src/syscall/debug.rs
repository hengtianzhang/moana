// SPDX-License-Identifier: Apache-2.0
//! 每线程硬件调试状态及 `AArch64` 调试控制编码。

use core::{ptr, slice};

use moa_align::{align_down, is_aligned};
use moa_uapi::{BreakpointAccess, BreakpointSize, BreakpointType, DebugContextOp, ErrorCode};

use super::{CapabilityKind, Invocation, InvocationError, KernelEntry, Tcb};
use crate::config::KernelConfig;

#[repr(C)]
#[derive(Debug, Default)]
pub(crate) struct DebugSlot {
    pub(crate) value: u64,
    pub(crate) control: u64,
}

/// 对象尾部依次存储本核实现的断点和观察点槽。
#[repr(C)]
#[derive(Debug)]
pub(crate) struct DebugContext {
    pub(crate) slots: &'static mut [DebugSlot],
    bound: *mut Tcb,
    pub(crate) single_step: u64,
    pub(crate) active: u32,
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
            address.write(Self { slots, bound: ptr::null_mut(), single_step: 0, active: 0 });
        }
    }

    fn set(
        &mut self,
        bp: usize,
        instruction_count: usize,
        address: u64,
        kind: u64,
        size: u64,
        access: u64,
    ) -> Result<(), InvocationError> {
        if address >= 1 << 48 {
            return Err(InvocationError::argument(ErrorCode::InvalidArgument, 1));
        }
        if bp < instruction_count {
            if kind != BreakpointType::Instruction.value() {
                return Err(InvocationError::argument(ErrorCode::InvalidArgument, 2));
            }
            if size != BreakpointSize::INSN.value() {
                return Err(InvocationError::argument(ErrorCode::InvalidArgument, 3));
            }
            if access != BreakpointAccess::Read.value() {
                return Err(InvocationError::argument(ErrorCode::InvalidArgument, 4));
            }
            if !is_aligned(address, 4) {
                return Err(InvocationError::new(ErrorCode::AlignmentError));
            }
            self.slots[bp].value = address;
            self.slots[bp].control = 1 | (2 << 1) | (15 << 5);
        } else {
            if kind != BreakpointType::Data.value() {
                return Err(InvocationError::argument(ErrorCode::InvalidArgument, 2));
            }
            if !matches!(size, 1 | 2 | 4 | 8) {
                return Err(InvocationError::argument(ErrorCode::InvalidArgument, 3));
            }
            if BreakpointAccess::try_from(access).is_none() {
                return Err(InvocationError::argument(ErrorCode::InvalidArgument, 4));
            }
            if !is_aligned(address, size) {
                return Err(InvocationError::new(ErrorCode::AlignmentError));
            }
            self.slots[bp].value = align_down(address, 8);
            let byte_select = ((1 << size) - 1) << (address & 7);
            self.slots[bp].control = 1 | (2 << 1) | ((access + 1) << 3) | (byte_select << 5);
        }
        self.active |= 1 << bp;
        Ok(())
    }

    fn write_breakpoint(&self, bp: usize, instruction_count: usize, words: &mut [u64; 5]) {
        *words = if bp < instruction_count {
            [
                self.slots[bp].value,
                BreakpointType::Instruction.value(),
                BreakpointSize::INSN.value(),
                BreakpointAccess::Read.value(),
                self.slots[bp].control & 1,
            ]
        } else {
            let control = self.slots[bp].control;
            let mask = (control >> 5) & 255;
            let offset = if mask == 0 { 0 } else { u64::from(mask.trailing_zeros()) };
            [
                self.slots[bp].value + offset,
                BreakpointType::Data.value(),
                u64::from(mask.count_ones()),
                ((control >> 3) & 3).saturating_sub(1),
                control & 1,
            ]
        };
    }
}

impl<C: KernelConfig, const RAM_BASE: u64> KernelEntry<'_, C, RAM_BASE> {
    pub(super) unsafe fn detach_debug(&mut self, context: *mut DebugContext) {
        // SAFETY: 对象和已绑定的线程由本核保活，双方的链接在同一入口清除。
        unsafe {
            let thread = (*context).bound;
            if !thread.is_null() {
                (*thread).debug = ptr::null_mut();
                (*thread).frame.set_single_step(false);
                (*context).bound = ptr::null_mut();
                self.syscall.restore_registers |= thread == self.current;
            }
        }
    }

    pub(super) unsafe fn invoke_debug(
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
                    self.detach_debug(context);
                    return Ok(());
                },
                DebugContextOp::ConfigureSingleStep => {
                    request.require(2, 0)?;
                    state.single_step = request.word(1);
                    self.syscall.result[0] = 0;
                    self.syscall.result_len = 1;
                },
                DebugContextOp::SetBreakpoint
                | DebugContextOp::GetBreakpoint
                | DebugContextOp::UnsetBreakpoint => {
                    request.require(if op == DebugContextOp::SetBreakpoint { 5 } else { 1 }, 0)?;
                    let bp = request.word(0);
                    if bp >= state.slots.len() as u64 {
                        return Err(InvocationError::range(0, state.slots.len() as u64 - 1));
                    }
                    let bp = usize::try_from(bp).unwrap();
                    match op {
                        DebugContextOp::SetBreakpoint => state.set(
                            bp,
                            breaks,
                            request.word(1),
                            request.word(2),
                            request.word(3),
                            request.word(4),
                        )?,
                        DebugContextOp::GetBreakpoint => {
                            state.write_breakpoint(bp, breaks, &mut self.syscall.result);
                            self.syscall.result_len = 5;
                            return Ok(());
                        },
                        _ => {
                            state.active &= !(1 << bp);
                            state.slots[bp] = DebugSlot::default();
                        },
                    }
                },
            }
            if let Some(thread) = state.bound.as_mut() {
                thread.frame.set_single_step(state.single_step != 0);
                self.syscall.restore_registers |= ptr::eq(thread, self.current);
            }
            Ok(())
        }
    }
}
