// SPDX-License-Identifier: Apache-2.0
//! 调试寄存器属于线程；未启用调试时不反复写硬件寄存器。

use core::{hint, ptr};

use moa_types::{newtype, repr_enum};
use moa_uapi::{BreakpointAccess, BreakpointId, BreakpointSize, BreakpointType};

use crate::arch::regs;
use crate::kernel::KERNEL;
use crate::object::{DebugContext, Tcb};

/// `AArch64` 指令占用的字节数。
pub(crate) const INSTRUCTION_BYTES: u64 = 4;

// DBGWVRn_EL1 保存 8 字节对齐的基址，BAS 选择块内的字节。
const WATCHPOINT_BYTES: u64 = 8;
const WATCHPOINT_ESR_WRITE: u64 = 1 << 6;

const MDSCR_SS: u32 = 1;
const MDSCR_TDCC: u32 = 1 << 12;
const MDSCR_MDE: u32 = 1 << 15;

repr_enum! {
    /// `ESR_EL1.EC` 报告的用户态调试异常类别。
    pub(crate) enum DebugException: u64 {
        Breakpoint = 0x30,
        SingleStep = 0x32,
        Watchpoint = 0x34,
        BreakInstruction = 0x3c,
    }
}

#[inline(always)]
pub(crate) const fn watchpoint_base(address: u64) -> u64 {
    moa_align::align_down(address, WATCHPOINT_BYTES)
}

newtype! {
    /// `DBGBCRn_EL1` 或 `DBGWCRn_EL1` 中的控制字。
    #[derive(Default)]
    pub(crate) struct DebugControl(u64);
}

impl DebugControl {
    const ENABLE: u64 = 1;
    // DBGBCRn_EL1.PMC 和 DBGWCRn_EL1.PAC 的 EL0 匹配编码相同。
    const MATCH_EL0: u64 = 0b10 << 1;
    const BYTE_SELECT_SHIFT: u32 = 5;
    const INSTRUCTION_BYTE_MASK: u64 = (1 << INSTRUCTION_BYTES) - 1;
    const WATCHPOINT_BYTE_MASK: u64 = (1 << WATCHPOINT_BYTES) - 1;
    const WATCHPOINT_ACCESS_SHIFT: u32 = 3;
    const WATCHPOINT_LOAD: u64 = 0b01 << Self::WATCHPOINT_ACCESS_SHIFT;
    const WATCHPOINT_STORE: u64 = 0b10 << Self::WATCHPOINT_ACCESS_SHIFT;
    const WATCHPOINT_ACCESS_MASK: u64 = Self::WATCHPOINT_LOAD | Self::WATCHPOINT_STORE;

    /// 匹配 EL0 执行的指令断点。
    pub(crate) const INSTRUCTION_BREAKPOINT: Self = Self::from(
        Self::ENABLE | Self::MATCH_EL0 | (Self::INSTRUCTION_BYTE_MASK << Self::BYTE_SELECT_SHIFT),
    );

    /// 匹配 EL0 内存访问的观察点。
    #[inline(always)]
    pub(crate) const fn watchpoint(
        address: u64,
        size: BreakpointSize,
        access: BreakpointAccess,
    ) -> Self {
        let access = match access {
            BreakpointAccess::Read => Self::WATCHPOINT_LOAD,
            BreakpointAccess::Write => Self::WATCHPOINT_STORE,
            BreakpointAccess::ReadWrite => Self::WATCHPOINT_ACCESS_MASK,
        };
        let byte_mask = ((1 << size.value()) - 1) << (address % WATCHPOINT_BYTES);
        Self::from(Self::ENABLE | Self::MATCH_EL0 | access | (byte_mask << Self::BYTE_SELECT_SHIFT))
    }

    #[inline(always)]
    pub(crate) const fn watchpoint_byte_mask(self) -> u64 {
        (self.value() >> Self::BYTE_SELECT_SHIFT) & Self::WATCHPOINT_BYTE_MASK
    }

    /// 读取已配置观察点的访问类型。硬件 LSC 从读访问的编码开始。
    #[inline(always)]
    pub(crate) const fn watchpoint_access_value(self) -> u64 {
        ((self.value() & Self::WATCHPOINT_ACCESS_MASK) - Self::WATCHPOINT_LOAD)
            >> Self::WATCHPOINT_ACCESS_SHIFT
    }

    #[inline(always)]
    const fn matches_watchpoint(self, address: u64, write: bool) -> bool {
        let access = if write { Self::WATCHPOINT_STORE } else { Self::WATCHPOINT_LOAD };
        self.value() & access != 0
            && self.watchpoint_byte_mask() & (1 << (address % WATCHPOINT_BYTES)) != 0
    }
}

/// 本核的硬件断点槽和观察点槽数量。
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub(crate) struct DebugSlots {
    pub(crate) breakpoint_count: u8,
    pub(crate) watchpoint_count: u8,
}

impl DebugSlots {
    pub(crate) const NONE: Self = Self { breakpoint_count: 0, watchpoint_count: 0 };

    #[inline]
    pub(crate) const fn slot_count(self) -> usize {
        self.breakpoint_count as usize + self.watchpoint_count as usize
    }

    #[inline(always)]
    const fn breakpoint_mask(self) -> u32 {
        (1 << self.breakpoint_count) - 1
    }
}

/// 读取 `ID_AA64DFR0_EL1` 报告的本核硬件调试槽数。
#[moa_sec_macros::init]
pub(crate) fn read_debug_slots() -> DebugSlots {
    let dfr0 = regs::id_aa64dfr0_el1();
    let debug_ver = dfr0 & 0xf;
    if debug_ver == 0 {
        return DebugSlots::NONE;
    }
    // BRPs 和 WRPs 分别编码为断点槽数减一和观察点槽数减一。
    DebugSlots {
        breakpoint_count: ((dfr0 >> 12) & 0xf) as u8 + 1,
        watchpoint_count: ((dfr0 >> 20) & 0xf) as u8 + 1,
    }
}

/// 本核实现的硬件调试槽，以及当前已启用的槽和单步状态。
#[derive(Debug)]
pub(crate) struct DebugRegisterState {
    /// 本核已装入的硬件槽所属上下文。
    owner: *const DebugContext,
    slots: u32,
    pub(crate) slot_counts: DebugSlots,
    step: bool,
}

impl DebugRegisterState {
    pub(crate) const fn new() -> Self {
        Self { owner: ptr::null(), slots: 0, slot_counts: DebugSlots::NONE, step: false }
    }

    /// 解绑时作废对象身份，保留硬件槽位图供下次恢复关闭旧槽。
    pub(crate) fn forget(&mut self, context: *const DebugContext) {
        if ptr::eq(self.owner, context) {
            self.owner = ptr::null();
        }
    }

    #[inline(always)]
    pub(crate) unsafe fn restore(&mut self, thread: *mut Tcb) {
        // SAFETY: 目标线程有效，硬件槽数量来自本处理器。
        unsafe {
            let context = (*thread).debug;
            let state = context.as_mut();
            let active = state.as_deref().map_or(0, DebugContext::enabled_slots);
            let step = state.as_deref().is_some_and(|s| s.step.remaining != 0);
            if active == 0 && !step && self.slots == 0 && !self.step {
                return;
            }
            hint::cold_path();
            let slots = if ptr::eq(self.owner, context) {
                let dirty = state.as_deref().map_or(0, |s| s.dirty_slots);
                (active ^ self.slots) | (active & dirty)
            } else {
                active | self.slots
            };
            let update_control = step != self.step || (!step && (active == 0) != (self.slots == 0));
            if slots == 0 && !update_control {
                return;
            }
            let control = update_control.then(|| {
                let monitor = u32::from(active != 0 || step);
                MDSCR_TDCC | (MDSCR_MDE * monitor) | (MDSCR_SS * u32::from(step))
            });
            load(state.as_deref(), slots, usize::from(self.slot_counts.breakpoint_count), control);
            if let Some(state) = state {
                state.dirty_slots = 0;
            }
            self.owner = if active == 0 { ptr::null() } else { context };
            self.slots = active;
            self.step = step;
        }
    }

    /// 启动或掉电恢复时，清除本核所有已实现槽的控制位和装载记录。
    pub(crate) unsafe fn reset(&mut self) {
        self.owner = ptr::null();
        self.slots = 0;
        self.step = false;
        let count = self.slot_counts.slot_count();
        if count == 0 {
            return;
        }
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                // SAFETY: 本核在 EL1 且已屏蔽异常，先解锁调试寄存器。
                unsafe { core::arch::asm!("msr oslar_el1, xzr", "isb", options(nostack)) };
            },
            _ => {},
        }
        let mask = u32::MAX >> (32 - count);
        // SAFETY: mask 只包含本核实际实现的槽，空上下文禁用所有槽。
        unsafe {
            load(None, mask, usize::from(self.slot_counts.breakpoint_count), Some(MDSCR_TDCC));
        }
    }
}

#[inline(never)]
unsafe fn load(state: Option<&DebugContext>, slots: u32, breaks: usize, control: Option<u32>) {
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
                let active = state.map_or(0, DebugContext::enabled_slots);
                let mut slots = slots;
                while slots != 0 {
                    let index = slots.trailing_zeros() as usize;
                    slots &= slots - 1;
                    let register = state.filter(|_| active & (1 << index) != 0).map(|s| {
                        let slot = s.hardware_slot(index);
                        (slot.address, slot.control.value())
                    });
                    if index < breaks {
                        breakpoint(index, register);
                    } else {
                        watchpoint(index - breaks, register);
                    }
                }
                if let Some(control) = control {
                    asm!("msr mdscr_el1, {}", in(reg) u64::from(control), options(nostack));
                }
                asm!("isb", options(nostack));
            }
        },
        _ => {
            let _ = (state, slots, breaks, control);
            unreachable!()
        },
    }
}

/// 识别触发异常的调试槽；多步执行未结束时直接恢复用户现场。
pub(crate) unsafe fn debug_exception(
    thread: *mut Tcb,
    class: DebugException,
    esr: u64,
) -> Option<[u64; 3]> {
    // SAFETY: 入口已经保存当前线程的用户现场，调试状态只在本核修改。
    unsafe {
        let state = (*thread).debug.as_mut();
        let (kind, address, id) = match class {
            DebugException::Breakpoint => {
                let pc = (*thread).frame.user.pc;
                let id = state.map_or(0, |s| {
                    let mask = KERNEL.get().context.debug.slot_counts.breakpoint_mask();
                    s.matching_id(mask, |slot| slot.address == pc)
                });
                (BreakpointType::Instruction, pc, id)
            },
            DebugException::Watchpoint => {
                let far = regs::far_el1();
                let id = state.map_or(0, |s| {
                    let mask = !KERNEL.get().context.debug.slot_counts.breakpoint_mask();
                    let write = esr & WATCHPOINT_ESR_WRITE != 0;
                    let address = watchpoint_base(far);
                    s.matching_id(mask, |slot| {
                        slot.address == address && slot.control.matches_watchpoint(far, write)
                    })
                });
                (BreakpointType::Data, far, id)
            },
            DebugException::SingleStep => {
                let id = state.as_ref().map_or(0, |state| state.step.id);
                if let Some(state) = state {
                    state.step.remaining = state.step.remaining.saturating_sub(1);
                    if state.step.remaining != 0 {
                        (*thread).frame.set_single_step(true);
                        return None;
                    }
                }
                (*thread).frame.set_single_step(false);
                (BreakpointType::SingleStep, (*thread).frame.user.pc, id)
            },
            DebugException::BreakInstruction => {
                (BreakpointType::Instruction, (*thread).frame.user.pc, BreakpointId::NONE.value())
            },
        };
        Some([kind.value(), address, id])
    }
}
