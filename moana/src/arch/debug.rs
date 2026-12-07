// SPDX-License-Identifier: Apache-2.0
//! 调试寄存器属于线程；未启用调试时不反复写硬件寄存器。

use moa_uapi::{BreakpointId, BreakpointType};

use super::regs::{self, DebugSlots};
use crate::kernel::KERNEL;
use crate::object::{DebugContext, Tcb};

/// 本核实现的硬件调试槽，以及当前已启用的槽和单步状态。
#[derive(Debug)]
pub(crate) struct DebugRegisterState {
    pub(crate) slots: u32,
    pub(crate) slot_counts: DebugSlots,
    pub(crate) step: bool,
}

impl DebugRegisterState {
    pub(crate) const fn new() -> Self {
        Self { slots: 0, slot_counts: DebugSlots::NONE, step: false }
    }
}

#[inline(always)]
pub(super) unsafe fn restore() {
    // SAFETY: 当前线程有效，硬件槽数量来自本处理器；EL0 不能修改这些寄存器。
    unsafe {
        let state = (*Tcb::current()).debug.as_ref();
        let active = state.map_or(0, |s| s.active);
        let step = state.is_some_and(|s| s.single_step != 0);
        let mut kernel = KERNEL.fake_lock();
        let debug = &mut kernel.context.debug;
        if active == 0 && !step && debug.slots == 0 && !debug.step {
            return;
        }
        load(state, active | debug.slots, usize::from(debug.slot_counts.breakpoint_count), step);
        debug.slots = active;
        debug.step = step;
    }
}

/// 启动或掉电恢复时，先清除本核所有已实现槽的控制位。
pub(crate) unsafe fn reset_debug(slots: DebugSlots) {
    let count = slots.slot_count();
    if count == 0 {
        return;
    }
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: 本核在 EL1 且已屏蔽异常，先解锁调试寄存器。
            unsafe { core::arch::asm!("msr oslar_el1, xzr", "isb", options(nostack)) };
        }
        _ => {}
    }
    let mask = u32::MAX >> (32 - count);
    // SAFETY: mask 只包含本核实际实现的槽，空上下文禁用所有槽。
    unsafe { load(None, mask, usize::from(slots.breakpoint_count), false) };
}

#[inline(never)]
unsafe fn load(state: Option<&DebugContext>, slots: u32, breaks: usize, step: bool) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use core::arch::asm;

            macro_rules! registers {
                ($name:ident, $value:literal, $control:literal; $($index:literal),+) => {
                    unsafe fn $name(index: usize, register: Option<(u64, u64)>) {
                        // SAFETY: 调用方使用本核实际实现的槽编号，寄存器在 EL1 可写。
                        unsafe {
                            match (index, register) {
                                $(($index, Some((value, control))) => asm!(
                                    concat!("msr ", $value, stringify!($index), "_el1, {value}"),
                                    concat!("msr ", $control, stringify!($index), "_el1, {control}"),
                                    value = in(reg) value, control = in(reg) control, options(nostack)
                                ),
                                ($index, None) => asm!(
                                    concat!("msr ", $control, stringify!($index), "_el1, xzr"),
                                    options(nostack)
                                ),)+
                                _ => unreachable!(),
                            }
                        }
                    }
                };
            }

            registers!(breakpoint, "dbgbvr", "dbgbcr"; 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15);
            registers!(watchpoint, "dbgwvr", "dbgwcr"; 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15);

            // SAFETY: 恢复当前线程的硬件槽，空现场会清除前一线程启用的调试状态。
            unsafe {
                let active = state.map_or(0, |s| s.active);
                let mut slots = slots;
                while slots != 0 {
                    let index = slots.trailing_zeros() as usize;
                    slots &= slots - 1;
                    let register = state.filter(|_| active & (1 << index) != 0).map(|s| {
                        let slot = &s.slots[index];
                        (slot.value, slot.control)
                    });
                    if index < breaks {
                        breakpoint(index, register);
                    } else {
                        watchpoint(index - breaks, register);
                    }
                }
                let mdscr = (1 << 12) | (u64::from(active != 0 || step) << 15) | u64::from(step);
                asm!("msr mdscr_el1, {mdscr}", "isb", mdscr = in(reg) mdscr, options(nostack));
            }
        }
        _ => { let _ = (state, slots, breaks, step); unreachable!() }
    }
}

/// 识别触发异常的调试槽；多步执行未结束时直接恢复用户现场。
pub(super) unsafe fn exception(class: u64, esr: u64) -> Option<[u64; 3]> {
    // SAFETY: 入口已经保存当前线程的用户现场，调试状态只在本核修改。
    unsafe {
        let tcb = Tcb::current();
        let slots = &KERNEL.get().context.debug.slot_counts;
        let state = (*tcb).debug.as_mut();
        let pc = (*tcb).frame.fault_ip();
        let breaks = usize::from(slots.breakpoint_count);
        let (kind, address, id) = match class {
            0x30 => {
                let slot = state.and_then(|s| {
                    s.slots[..breaks].iter().find(|slot| slot.control & 1 != 0 && slot.value == pc)
                });
                (BreakpointType::Instruction, pc, slot.map_or(0, |slot| slot.id))
            },
            0x34 => {
                let far = regs::far_el1();
                let slot = state.and_then(|s| {
                    let access = if esr & (1 << 6) == 0 { 1 << 3 } else { 1 << 4 };
                    s.slots[breaks..].iter().find(|slot| {
                        slot.control & 1 != 0
                            && slot.control & access != 0
                            && slot.value == far & !7
                            && slot.control & (1 << (5 + (far & 7))) != 0
                    })
                });
                (BreakpointType::Data, far, slot.map_or(0, |slot| slot.id))
            },
            0x32 => {
                let id = state.as_ref().map_or(0, |state| state.step_id);
                if let Some(state) = state {
                    state.single_step = state.single_step.saturating_sub(1);
                    if state.single_step != 0 {
                        (*tcb).frame.set_single_step(true);
                        return None;
                    }
                }
                (*tcb).frame.set_single_step(false);
                (BreakpointType::SingleStep, pc, id)
            },
            0x3c => (BreakpointType::Instruction, pc, BreakpointId::NONE.value()),
            _ => unreachable!(),
        };
        Some([kind.value(), address, id])
    }
}
