// SPDX-License-Identifier: Apache-2.0
//! Interrupt delivery, timer reload, and thread scheduling exit in the ARM core.

use core::ptr;

use moa_boot::{FIRST_LPI, IrqchipConfig, MAX_GIC_IRQS};
use moa_time::Tick;

use super::exit;
use crate::arch::{irq, timer};
use crate::config::KernelConfig;
use crate::kernel::{KERNEL, KernelState};
use crate::object::{Tcb, TcbSlot};

#[moa_sec_macros::trap]
pub(super) extern "C" fn handle_interrupt<C: KernelConfig>(current: *mut Tcb) -> ! {
    const TTBR_SELECT_BIT: u64 = 1 << 55;

    // SAFETY: The IRQ entry code has masked exceptions. This core has exclusive access to the
    // interrupt controller and scheduler state.
    unsafe {
        let mut kernel = KERNEL.fake_lock();
        // EL0 IRQ entry checks the saved ELR_EL1. The target address after user jump
        // may lie on the TTBR1 side.
        if C::CPU_CAP.has_mitigation_v2
            && !current.is_null()
            && (*current).frame.user.pc & TTBR_SELECT_BIT != 0
        {
            kernel.errata.harden_branch_predictor::<C>();
        }
        let next = interrupt::<C>(&mut kernel, current);
        // EL0 vector passes the interrupted thread, EL1 idle entry passes a null pointer.
        if !next.is_null() && current == next {
            exit::return_to_current(next)
        }
        dispatch::<C>(&mut kernel, current, next)
    }
}

/// Initialize the scheduler timer and start the first thread.
#[moa_sec_macros::init]
pub(crate) unsafe fn begin<C: KernelConfig>(thread: *mut Tcb) -> ! {
    let mut kernel = unsafe { KERNEL.fake_lock() };
    unsafe {
        kernel.sched.accounted_at = timer::counter();
        kernel.make_ready(thread);
        let thread = kernel.schedule(ptr::null_mut());
        kernel.context.fp.init_fp();
        kernel.context.timer.reset();
        irq::irqchip_unmask::<C>(kernel.cpuid(), u32::from(C::TIMER_INTID));
        if C::CPU_CAP.has_pmuv3 {
            irq::irqchip_unmask::<C>(kernel.cpuid(), u32::from(C::PMU_INTID));
        }
        let deadline = kernel.next_deadline(thread);
        kernel.context.timer.update(deadline);
        dispatch::<C>(&mut kernel, ptr::null_mut(), thread)
    }
}

pub(crate) fn preemption_pending<C: KernelConfig>(kernel: &KernelState, current: *mut Tcb) -> bool {
    // SAFETY: Initialize the interrupt interface, with the current thread and IRQ table exclusively
    // owned by this core.
    unsafe {
        irq::irqchip_pending::<C>(kernel.irq.lines) || {
            let deadline = kernel.next_deadline(current);
            deadline != Tick::MAX && timer::counter() >= deadline
        }
    }
}

#[inline(always)]
unsafe fn interrupt<C: KernelConfig>(kernel: &mut KernelState, current: *mut Tcb) -> *mut Tcb {
    // SAFETY: Exception entry and idle polling have both disabled IRQ.
    unsafe {
        let ack = irq::irqchip_acknowledge::<C>();
        if (MAX_GIC_IRQS..FIRST_LPI).contains(&ack.intid) {
            return current;
        }
        let now = timer::counter();
        irq::irqchip_handoff::<C>(ack);
        kernel.account::<C>(current, now);
        let timer_irq = ack.intid == u32::from(C::TIMER_INTID);
        let pmu_irq = C::CPU_CAP.has_pmuv3 && ack.intid == u32::from(C::PMU_INTID);
        if pmu_irq {
            kernel.context.pmu.harvest_overflows();
        }
        let end_interrupt = if ack.intid >= FIRST_LPI {
            let index = ack.intid.wrapping_sub(kernel.irq.lpi_base) as usize;
            if let Some(&line) = kernel.irq.lpis.get(index)
                && let Some(state) = line.as_ref()
            {
                kernel.signal_irq::<C>(state);
            }
            false
        } else if !timer_irq
            && !pmu_irq
            && let Some(&line) = kernel.irq.lines.get(ack.intid as usize)
            && let Some(state) = line.as_mut()
        {
            kernel.notify_irq::<C>(state, ack.token);
            false
        } else {
            true
        };
        let (next, deadline) = if let Some(thread) = current.as_ref()
            && let Some(deadline) = kernel.continuation_deadline(thread)
        {
            (current, deadline)
        } else {
            kernel.schedule_accounted::<C>(current, now)
        };
        // The timer interrupt is level-triggered. Before deactivation, clear expired compare values
        // or disable the timer.
        kernel.context.timer.update(deadline);
        if end_interrupt {
            // CNTV update completed with instruction synchronization. GICv3
            // deactivated via system registers.
            if !timer_irq || matches!(C::IRQCHIP, IrqchipConfig::GicV2(_)) {
                moa_barrier::system_complete();
            }
            irq::irqchip_end::<C>(ack.token);
        }
        next
    }
}

/// When a short call is completed and the original thread continues execution, its absolute
/// deadline is still guaranteed by this core timer.
pub(super) unsafe fn finish_syscall<C: KernelConfig>(
    kernel: &mut KernelState,
    thread: *mut Tcb,
) -> ! {
    // SAFETY: Entry has settled the budget according to current time and saved the context. This
    // core exclusively owns all queues.
    unsafe {
        if let Some(deadline) = kernel.continuation_deadline(&*thread) {
            kernel.context.timer.update(deadline);
            if !kernel.syscall.restore_registers {
                exit::return_to_current(thread)
            }
            dispatch::<C>(kernel, thread, thread);
        }
        finish::<C>(kernel, thread)
    }
}

pub(super) unsafe fn finish<C: KernelConfig>(kernel: &mut KernelState, current: *mut Tcb) -> ! {
    unsafe {
        let (next, deadline) = kernel.finish_schedule::<C>(current, timer::counter());
        kernel.context.timer.update(deadline);
        dispatch::<C>(kernel, current, next)
    }
}

/// Wait for interrupt when no runnable threads are present, then install the selected thread and
/// its address space.
unsafe fn dispatch<C: KernelConfig>(
    kernel: &mut KernelState,
    mut current: *mut Tcb,
    mut next: *mut Tcb,
) -> ! {
    // SAFETY: Current is the thread obtained by the caller at entry. After entering idle, this core
    // no longer holds the current thread.
    unsafe {
        if next.is_null() {
            if C::CPU_CAP.has_pmuv3 {
                kernel.context.pmu.idle();
            }
            if !current.is_null() {
                current = ptr::null_mut();
                Tcb::set_current(current);
            }
            while next.is_null() {
                wait_irq();
                next = interrupt::<C>(kernel, ptr::null_mut());
            }
        }
        let ttbr = kernel
            .validated_mmu::<C, false>((*next).cap(TcbSlot::VSpace))
            .unwrap_or(kernel.vm.empty_mmu);
        if current != next {
            Tcb::set_current(next);
        }
        exit::return_to_user::<C>(kernel, next, ttbr)
    }
}

fn wait_irq() {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            moa_barrier::system_complete();
            // SAFETY: Idle keeps DAIF masked, and explicitly acknowledges pending
            // IRQ after waking from WFI.
            unsafe { core::arch::asm!("wfi", options(nostack, preserves_flags)) }
        },
        _ => unreachable!(),
    }
}
