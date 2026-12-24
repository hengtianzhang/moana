// SPDX-License-Identifier: Apache-2.0
//! Convert EL0 synchronous exceptions and `SError` to kernel faults or recovery execution.

use moa_boot::USER_STACK_TOP;
use moa_uapi::FaultLabel;

use super::dispatch::finish;
use super::{exit, status};
use crate::arch::cpu::DebugException;
use crate::arch::{self, cpu, regs, timer};
use crate::config::KernelConfig;
use crate::kernel::KERNEL;
use crate::object::{Tcb, ThreadState};

#[moa_sec_macros::trap]
pub(super) extern "C" fn handle_user_exception<C: KernelConfig>(class: u64, esr: u64) -> ! {
    // SAFETY: Exception entry has saved the current thread's context, FAR and ESR from
    // the same exception abort.
    unsafe {
        let current = Tcb::current();
        if matches!(class, status::ESR_EC_LEL_DABT | status::ESR_EC_LEL_IABT) {
            let instruction = class == status::ESR_EC_LEL_IABT;
            let far = regs::far_el1();
            if C::CPU_CAP.has_mitigation_v2 && instruction && far >= USER_STACK_TOP {
                KERNEL.fake_lock().errata.harden_branch_predictor::<C>();
            }
            fault::<C>(current, FaultLabel::Vm, &[far, esr, u64::from(instruction)])
        }
        handle_non_vm_exception::<C>(current, class, esr)
    }
}

// Floating-point and debug exceptions require additional context handling. Avoid saving registers
// for them on the VM failure path.
#[inline(never)]
unsafe fn handle_non_vm_exception<C: KernelConfig>(current: *mut Tcb, class: u64, esr: u64) -> ! {
    // SAFETY: User exception entry has saved integer context. The current TCB is always exclusively
    // owned by this core.
    unsafe {
        if class == status::ESR_EC_FP_ASIMD && cpu::fp_exception(current) {
            exit::return_to_current(current);
        }
        let debug_exception = DebugException::try_from(class);
        if C::CPU_CAP.has_mitigation_v2
            && (class == status::ESR_EC_PC_ALIGN
                || matches!(
                    debug_exception,
                    Some(DebugException::Breakpoint | DebugException::SingleStep)
                ))
            && (*current).frame.user.pc >= USER_STACK_TOP
        {
            KERNEL.fake_lock().errata.harden_branch_predictor::<C>();
        }
        let Some(class) = debug_exception else {
            fault::<C>(current, FaultLabel::UserException, &[esr, 0, 0])
        };
        if let Some(details) = cpu::debug_exception(current, class, esr) {
            fault::<C>(current, FaultLabel::Debug, &details);
        }
        exit::return_to_stepping_thread(current)
    }
}

#[moa_sec_macros::trap]
pub(super) extern "C" fn handle_user_serror() -> ! {
    if !status::serror_can_resume() {
        arch::__halt();
    }
    // SAFETY: EL0 exception entry has disabled exceptions and saved the current thread's context.
    unsafe { exit::return_to_current(Tcb::current()) }
}

unsafe fn fault<C: KernelConfig>(current: *mut Tcb, label: FaultLabel, details: &[u64; 3]) -> ! {
    unsafe {
        let mut k = KERNEL.fake_lock();
        let pc = (*current).frame.user.pc;
        k.account::<C>(current, timer::counter());
        if (*current).state == ThreadState::Runnable {
            k.raise_exception::<C>(current, label, pc, details);
        }
        finish::<C>(&mut k, current)
    }
}
