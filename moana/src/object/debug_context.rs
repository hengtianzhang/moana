// SPDX-License-Identifier: Apache-2.0
//! 每线程断点和单步状态。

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

/// 一个硬件断点或观察点的寄存器值和用户可见 ID。
#[repr(C)]
#[derive(Debug, Default)]
pub(crate) struct HardwareDebugSlot {
    /// 指令地址或按 8 字节对齐的观察点基址。
    pub(crate) address: u64,
    pub(crate) control: DebugControl,
    pub(crate) id: u64,
}

#[repr(C)]
#[derive(Debug)]
pub(crate) struct SingleStepState {
    pub(crate) remaining: u64,
    /// 步数耗尽后仍可通过此 ID 查询。
    pub(crate) id: u64,
}

impl SingleStepState {
    const EMPTY: Self = Self { remaining: 0, id: 0 };
}

/// 对象尾部依次存储本核实现的硬件断点和观察点槽。
#[repr(C)]
#[derive(Debug)]
pub(crate) struct DebugContext {
    hardware_slots: &'static mut [HardwareDebugSlot],
    /// 第 i 位对应硬件槽表中的第 i 项。
    enabled_slots: u32,
    /// 自上次装载后写过的槽，包含删除后在同一位置重新设置的槽。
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

    /// 按槽号查找符合条件的第一个启用槽，找不到时返回零。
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
            // SAFETY: set_hardware 只为本对象尾部实际分配的槽置位。
            let slot = unsafe { self.hardware_slots.get_unchecked(index) };
            if matches(slot) {
                return slot.id;
            }
        }
        0
    }

    pub(super) const unsafe fn init(address: *mut Self, bytes: usize) {
        let count = (bytes - size_of::<Self>()) / size_of::<HardwareDebugSlot>();
        // SAFETY: Retype 已清零独占的存储，写入切片引用后头部才可读取。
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
    /// 解除已绑定的线程。返回是否实际解除了绑定。
    pub(crate) unsafe fn detach_debug(
        &mut self,
        current: *mut Tcb,
        context: *mut DebugContext,
    ) -> bool {
        // SAFETY: 对象和已绑定的线程由本核保活，双方的链接在同一入口清除。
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
        // SAFETY: 分发器和能力派生链保活调试对象，绑定期间目标线程由本核独占。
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
            // 单步期间的系统调用返回前仍须同步 SPSR.SS。
            let stepping = state.step.remaining != 0;
            let sync_step = stepping || sync_inactive_step;
            if sync_step && let Some(thread) = state.bound_thread.as_mut() {
                thread.frame.set_single_step(stepping);
            }
            if state.bound_thread == request.thread {
                if sync_step {
                    self.syscall.restore_registers = true;
                } else {
                    // 只改硬件槽时就地同步，系统调用仍可快速返回原线程。
                    self.context.debug.restore(request.thread);
                }
            }
            Ok(())
        }
    }
}
