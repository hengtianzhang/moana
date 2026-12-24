// SPDX-License-Identifier: Apache-2.0
//! Debug registers belong to a thread. Hardware register writes are not performed
//! when debugging is disabled.

use core::{hint, ptr};

use moa_types::{newtype, repr_enum};
use moa_uapi::{BreakpointAccess, BreakpointId, BreakpointSize, BreakpointType};

use crate::arch::regs;
use crate::kernel::KERNEL;
use crate::object::{DebugContext, Tcb};

/// Number of bytes occupied by `AArch64` instructions.
pub(crate) const INSTRUCTION_BYTES: u64 = 4;

// DBGWVRn_EL1 saves an 8-byte-aligned base address, BAS selects the byte within the block.
const WATCHPOINT_BYTES: u64 = 8;
const WATCHPOINT_ESR_WRITE: u64 = 1 << 6;

const MDSCR_SS: u32 = 1;
const MDSCR_TDCC: u32 = 1 << 12;
const MDSCR_MDE: u32 = 1 << 15;

repr_enum! {
    /// The user space debugging exception category reported in `ESR_EL1.EC`.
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
    /// Control words in `DBGBCRn_EL1` or `DBGWCRn_EL1`.
    #[derive(Default)]
    pub(crate) struct DebugControl(u64);
}

impl DebugControl {
    const ENABLE: u64 = 1;
    // The EL0 match encodings for DBGBCRn_EL1.PMC and DBGWCRn_EL1.PAC are identical.
    const MATCH_EL0: u64 = 0b10 << 1;
    const BYTE_SELECT_SHIFT: u32 = 5;
    const INSTRUCTION_BYTE_MASK: u64 = (1 << INSTRUCTION_BYTES) - 1;
    const WATCHPOINT_BYTE_MASK: u64 = (1 << WATCHPOINT_BYTES) - 1;
    const WATCHPOINT_ACCESS_SHIFT: u32 = 3;
    const WATCHPOINT_LOAD: u64 = 0b01 << Self::WATCHPOINT_ACCESS_SHIFT;
    const WATCHPOINT_STORE: u64 = 0b10 << Self::WATCHPOINT_ACCESS_SHIFT;
    const WATCHPOINT_ACCESS_MASK: u64 = Self::WATCHPOINT_LOAD | Self::WATCHPOINT_STORE;

    /// Match EL0 execution exception breakpoints.
    pub(crate) const INSTRUCTION_BREAKPOINT: Self = Self::from(
        Self::ENABLE | Self::MATCH_EL0 | (Self::INSTRUCTION_BYTE_MASK << Self::BYTE_SELECT_SHIFT),
    );

    /// Watchpoints for EL0 memory accesses.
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

    /// Read the access type configured for the watchpoint. The hardware LSC starts from the
    /// encoding of read accesses.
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

/// Number of hardware breakpoint slots and watchpoint slots for this core.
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

/// Read the number of hardware debug monitors for this core reported in `ID_AA64DFR0_EL1`.
#[moa_sec_macros::init]
pub(crate) fn read_debug_slots() -> DebugSlots {
    let dfr0 = regs::id_aa64dfr0_el1();
    let debug_ver = dfr0 & 0xf;
    if debug_ver == 0 {
        return DebugSlots::NONE;
    }
    // BRPs and WRPs are encoded as breakpoint slot count minus one and
    // watchpoint slot count minus one.
    DebugSlots {
        breakpoint_count: ((dfr0 >> 12) & 0xf) as u8 + 1,
        watchpoint_count: ((dfr0 >> 20) & 0xf) as u8 + 1,
    }
}

/// This core implements the hardware debug channel, along with the currently enabled channels and
/// single-step state.
#[derive(Debug)]
pub(crate) struct DebugRegisterState {
    /// This core's hardware slot's associated context.
    owner: *const DebugContext,
    slots: u32,
    pub(crate) slot_counts: DebugSlots,
    step: bool,
}

impl DebugRegisterState {
    pub(crate) const fn new() -> Self {
        Self { owner: ptr::null(), slots: 0, slot_counts: DebugSlots::NONE, step: false }
    }

    /// Invalidate object identity upon unbinding, retain hardware slot map for subsequent recovery
    /// of the closed slot.
    pub(crate) fn forget(&mut self, context: *const DebugContext) {
        if ptr::eq(self.owner, context) {
            self.owner = ptr::null();
        }
    }

    #[inline(always)]
    pub(crate) unsafe fn restore(&mut self, thread: *mut Tcb) {
        // SAFETY: The target thread is valid. The hardware slot count comes from this processor.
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

    /// On startup or resume from powerdown, clear the control bits and load records for all
    /// implemented slots of this core.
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
                // SAFETY: This core is at EL1 and exceptions are disabled. First
                // unlock the debug registers.
                unsafe { core::arch::asm!("msr oslar_el1, xzr", "isb", options(nostack)) };
            },
            _ => {},
        }
        let mask = u32::MAX >> (32 - count);
        // SAFETY: Mask includes only the slots actually implemented by this core. Empty context
        // disables all slots.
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
                        // SAFETY: The caller uses the actual slot number implemented by this core,
                        // and the register is writable in EL1.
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

            // SAFETY: Restore the hardware slot for the current thread. An empty context will clear
            // the debugging state enabled by the previous thread.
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

/// Identify the debug slot that triggers exceptions. Directly restore user context without
/// completing multi-step execution.
pub(crate) unsafe fn debug_exception(
    thread: *mut Tcb,
    class: DebugException,
    esr: u64,
) -> Option<[u64; 3]> {
    // SAFETY: The entry saves the user context of the current thread. Debug state is
    // modified only on this core.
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
