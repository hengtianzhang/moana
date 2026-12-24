// SPDX-License-Identifier: Apache-2.0
//! This core exclusively owns the `PMUv3` registers and the running counter context.

use core::ptr;

use moa_barrier::context_sync;
use moa_boot::{KernelBootStatus, Result};
use moa_uapi::{ErrorCode, PmuEvent};

use crate::arch::regs;
use crate::config::KernelConfig;
use crate::object::{PmuContext, Tcb};
use crate::syscall::{self, InvocationError};

const PMUVER_SHIFT: u32 = 8;
const PMUVER_V3P1: u8 = 4;
const PMUVER_V3P5: u8 = 6;
const PMCR_E: u64 = 1;
const PMCR_LC: u64 = 1 << 6;
const PMCR_LP: u64 = 1 << 7;
const PMCR_N_SHIFT: u32 = 11;
const PMCR_N_MASK: u64 = 0x1f;

pub(crate) const PMU_CYCLE_COUNTER: u8 = 31;

// P=1 excludes EL1 and EL3, NSH=0 excludes EL2, U=0 allows EL0.
const EL0_FILTER: u64 = 1 << 31;
// P=0 allows EL1, M=1 excludes EL3, NSH=0 excludes EL2.
const CORE_FILTER: u64 = 1 << 26;

macro_rules! write_register {
    ($write:ident, $reg:ident) => {
        #[inline(always)]
        fn $write(value: u64) {
            cfg_select! {
                all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                    // SAFETY: The caller verifies `PMUv3` in EL1 exclusive this core’s hardware.
                    unsafe {
                        core::arch::asm!(
                            concat!("msr ", stringify!($reg), ", {}"),
                            in(reg) value,
                            options(nomem, nostack, preserves_flags),
                        );
                    }
                }
                _ => { let _ = value; unreachable!() }
            }
        }
    };
}

write_register!(write_pmuserenr, pmuserenr_el0);
write_register!(write_pmcr, pmcr_el0);
write_register!(write_pmcntenclr, pmcntenclr_el0);
write_register!(write_pmintenclr, pmintenclr_el1);
write_register!(write_pmovsclr, pmovsclr_el0);
write_register!(write_pmccfiltr, pmccfiltr_el0);
write_register!(write_pmccntr, pmccntr_el0);
write_register!(write_pmxevtyper, pmxevtyper_el0);
write_register!(write_pmxevcntr, pmxevcntr_el0);
write_register!(write_pmintenset, pmintenset_el1);
write_register!(write_pmcntenset, pmcntenset_el0);
write_register!(write_pmselr, pmselr_el0);

#[inline(always)]
fn version() -> u8 {
    ((regs::id_aa64dfr0_el1() >> PMUVER_SHIFT) & 0xf).truncate()
}

/// First check the ID register, then access the PMU register.
#[inline(always)]
pub(crate) fn check_pmu<C: KernelConfig>() -> Result<()> {
    if C::CPU_CAP.has_pmuv3 && matches!(version(), 0 | 0xf) {
        return Err(KernelBootStatus::CPU_CAP_MISMATCH);
    }
    Ok(())
}

#[derive(Debug)]
pub(crate) struct PmuRegisterState {
    owner: *mut PmuContext,
    core: *mut PmuContext,
    running_threads: usize,
    pub(crate) events: [u64; 2],
    pub(crate) event_counters: u8,
    wide_event_selector: bool,
    long_event_counters: bool,
}

impl PmuRegisterState {
    pub(crate) const fn new() -> Self {
        Self {
            owner: ptr::null_mut(),
            core: ptr::null_mut(),
            running_threads: 0,
            events: [0; 2],
            event_counters: 0,
            wide_event_selector: false,
            long_event_counters: false,
        }
    }

    #[moa_sec_macros::init]
    pub(crate) fn init(&mut self) {
        let version = version();
        self.event_counters = ((regs::pmcr_el0() >> PMCR_N_SHIFT) & PMCR_N_MASK).truncate();
        self.wide_event_selector = version >= PMUVER_V3P1;
        self.long_event_counters = version >= PMUVER_V3P5;
        self.events[0] = 1 << PmuEvent::CPU_CYCLES.value();
        if self.event_counters != 0 {
            let low = regs::pmceid0_el0();
            let high = regs::pmceid1_el0();
            self.events[0] |= (low & u64::from(u32::MAX)) | (high << 32);
            self.events[0] &= !((1 << PmuEvent::SW_INCR.value()) | (1 << PmuEvent::CHAIN.value()));
            if self.wide_event_selector {
                self.events[1] = (low >> 32) | (high & !u64::from(u32::MAX));
            }
        }
        self.reset();
    }

    pub(crate) fn accepts_event(&self, event: PmuEvent) -> bool {
        if !self.wide_event_selector && event.value() > 0x03ff {
            return false;
        }
        event.bitmap_support(&self.events).unwrap_or(self.event_counters != 0)
    }

    /// Reset this core's PMU registers. First save active counts with `pause()`.
    pub(crate) fn reset(&mut self) {
        let flags = if self.long_event_counters { PMCR_LP } else { 0 };
        let mask = (1 << PMU_CYCLE_COUNTER) | ((1 << self.event_counters) - 1);
        write_pmuserenr(0u64);
        write_pmcr(flags | PMCR_LC);
        write_pmcntenclr(mask);
        write_pmintenclr(mask);
        write_pmovsclr(mask);
        write_pmcr(flags | PMCR_LC | PMCR_E);
        context_sync();
    }

    pub(crate) unsafe fn start(&mut self, context: *mut PmuContext) -> syscall::Result<()> {
        // SAFETY: The caller keeps the object alive. This core has exclusive access to
        // the context and hardware.
        unsafe {
            let context = &mut *context;
            if !context.can_start() {
                return Err(InvocationError::new(ErrorCode::IllegalOperation));
            }
            if context.running
                || !self.core.is_null()
                || (context.core && self.running_threads != 0)
            {
                return Err(InvocationError::new(ErrorCode::ResourceBusy));
            }
            for counter in context.counters_mut() {
                counter.count = 0;
            }
            context.running = true;
            if context.core {
                Self::load(context);
                let owner = ptr::from_mut(context);
                self.core = owner;
                self.owner = owner;
            } else {
                self.running_threads += 1;
            }
        }
        Ok(())
    }

    /// When entering the scheduler's idle loop, only decrement the thread count.
    pub(crate) unsafe fn idle(&mut self) {
        if self.core.is_null() {
            // SAFETY: The caller is in exclusive core state and has disabled IRQs.
            unsafe { self.pause() };
        }
    }

    /// After power state transition completion, continue the previous
    /// core-level measurement retained.
    pub(crate) unsafe fn resume_core(&mut self) {
        // SAFETY: Count saved before firmware entry. The entire-core context
        // remains alive for this core.
        if self.owner.is_null()
            && let Some(context) = unsafe { self.core.as_ref() }
        {
            Self::load(context);
            self.owner = self.core;
        }
    }

    #[inline(always)]
    pub(crate) unsafe fn restore(&mut self, thread: *mut Tcb) {
        if self.running_threads == 0 {
            return;
        }
        // SAFETY: The caller keeps the target TCB and its PMU context alive. This core has
        // exclusive access to both.
        let next = unsafe {
            let context = (*thread).pmu;
            if context.as_ref().is_some_and(|context| context.running) {
                context
            } else {
                ptr::null_mut()
            }
        };
        if self.owner != next {
            // SAFETY: This core switches the PMU counter ownership during exception masking.
            unsafe {
                self.pause();
                if let Some(context) = next.as_ref() {
                    Self::load(context);
                    self.owner = next;
                }
            }
        }
    }

    pub(crate) unsafe fn pause(&mut self) {
        // SAFETY: The active context is kept alive by this core and can only be detached after
        // hardware shutdown.
        unsafe {
            if let Some(context) = self.owner.as_ref() {
                let mask = u64::from(context.mask);
                write_pmcntenclr(mask);
                write_pmintenclr(mask);
                context_sync();
                self.harvest_overflows();
                for counter in (*self.owner).counters_mut() {
                    counter.count = counter.count.saturating_add(self.read_counter(counter.index));
                }
                self.owner = ptr::null_mut();
            }
        }
    }

    pub(crate) unsafe fn stop(&mut self, context: *mut PmuContext) {
        // SAFETY: The caller keeps the target alive and has exclusive access
        // to this core's PMU state.
        unsafe {
            if !(*context).running {
                return;
            }
            if self.owner == context {
                self.pause();
            }
            if self.core == context {
                self.core = ptr::null_mut();
            } else {
                self.running_threads -= 1;
            }
            (*context).running = false;
        }
    }

    pub(crate) unsafe fn write_counts(&mut self, context: *mut PmuContext, output: &mut [u64]) {
        let live = self.owner == context;
        // SAFETY: This core masks IRQ. The entire core counter is disabled
        // throughout the snapshot period.
        unsafe {
            let freeze = live && (*context).core;
            let mask = u64::from((*context).mask);
            if freeze {
                write_pmcntenclr(mask);
                context_sync();
            }
            if live {
                self.harvest_overflows();
            }
            let (records, _) = output.as_chunks_mut::<2>();
            for (counter, words) in (*context).counters().iter().zip(records) {
                let delta = if live { self.read_counter(counter.index) } else { 0 };
                words[0] = u64::from(counter.event.value());
                words[1] = counter.count.saturating_add(delta);
            }
            if freeze {
                write_pmcntenset(mask);
                context_sync();
            }
        }
    }

    pub(crate) unsafe fn harvest_overflows(&mut self) {
        let status = regs::pmovsclr_el0();
        if status == 0 {
            return;
        }
        write_pmovsclr(status);
        context_sync();
        // SAFETY: Current hardware ownership and cumulative values are accessed by this
        // core when IRQs are masked.
        if let Some(context) = unsafe { self.owner.as_mut() } {
            for counter in context.counters_mut() {
                if status & (1 << counter.index) != 0 {
                    if counter.index == PMU_CYCLE_COUNTER || self.long_event_counters {
                        counter.count = u64::MAX;
                    } else {
                        counter.count = counter.count.saturating_add(1 << 32);
                    }
                }
            }
        }
    }

    fn load(context: &PmuContext) {
        let filter = if context.core { CORE_FILTER } else { EL0_FILTER };
        for counter in context.counters() {
            if counter.index == PMU_CYCLE_COUNTER {
                write_pmccfiltr(filter);
                write_pmccntr(0u64);
            } else {
                select(counter.index);
                write_pmxevtyper(filter | u64::from(counter.event.value()));
                write_pmxevcntr(0u64);
            }
        }
        let mask = u64::from(context.mask);
        write_pmovsclr(mask);
        write_pmintenset(mask);
        write_pmcntenset(mask);
        context_sync();
    }

    #[inline(always)]
    fn read_counter(&self, index: u8) -> u64 {
        if index == PMU_CYCLE_COUNTER {
            return regs::pmccntr_el0();
        }
        select(index);
        let value = regs::pmxevcntr_el0();
        if self.long_event_counters { value } else { value & u64::from(u32::MAX) }
    }
}

#[inline(always)]
fn select(index: u8) {
    write_pmselr(u64::from(index));
    context_sync();
}

#[cfg(test)]
mod tests {
    use moa_uapi::PmuEvent;

    use super::PmuRegisterState;

    #[test]
    fn raw_event_codes_require_a_programmable_counter_and_fit_the_selector() {
        let mut pmu = PmuRegisterState::new();
        assert!(!pmu.accepts_event(PmuEvent::from(0x00c0)));
        pmu.event_counters = 1;
        assert!(pmu.accepts_event(PmuEvent::from(0x00c0)));
        assert!(pmu.accepts_event(PmuEvent::from(0x03ff)));
        assert!(!pmu.accepts_event(PmuEvent::from(0x0400)));
        pmu.wide_event_selector = true;
        assert!(pmu.accepts_event(PmuEvent::from(0x0400)));
        assert!(!pmu.accepts_event(PmuEvent::SAMPLE_POP));
        pmu.events[1] = 1;
        assert!(pmu.accepts_event(PmuEvent::SAMPLE_POP));
    }
}
