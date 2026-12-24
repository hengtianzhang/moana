// SPDX-License-Identifier: Apache-2.0
//! Perform the local power transition with DAIF masked. Both resume paths
//! share the same scheduler exit.

use moa_boot::PsciFunction;
use moa_time::Tick;
use moa_uapi::ErrorCode;

use super::resume::{self, Resume};
use crate::arch::irq::ItsState;
use crate::arch::{self, Timer, irq, timer};
use crate::config::{KernelConfig, SuspendState};
use crate::kernel::KernelState;
use crate::object::Tcb;
use crate::syscall::{InvocationError, Result};

/// Processor and distributor context saved during power loss.
#[derive(Debug)]
#[repr(C)]
pub(crate) struct PowerState {
    pub(crate) spi_save: &'static mut [u8],
    pub(crate) its: &'static mut [ItsState],
    pub(crate) resume: Resume,
}

impl PowerState {
    pub(crate) const fn new() -> Self {
        Self { spi_save: &mut [], its: &mut [], resume: Resume::new() }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum SleepMode {
    Light,
    Deep,
    Offline,
}

/// Before entering firmware, reserve the board's exit latency for the release
/// queue and domain switches.
fn wake_deadline(k: &KernelState, state: &SuspendState) -> Result<Option<Tick>> {
    // Tasks consume execution budget only while running. The timer for the release queue and domain
    // windows must be able to wake this core.
    let wall = k.sched.wall_deadline();
    if wall != Tick::MAX && !state.timer_wakes {
        return Err(InvocationError::new(ErrorCode::ResourceBusy));
    }
    let alarm = (wall != Tick::MAX).then(|| wall.saturating_sub(state.exit_ticks));
    if alarm.is_some_and(|d| d <= timer::counter()) {
        return Err(InvocationError::new(ErrorCode::ResourceBusy));
    }
    Ok(alarm)
}

pub(crate) unsafe fn sleep<C: KernelConfig>(
    k: &mut KernelState,
    current: *mut Tcb,
    state: &SuspendState,
    mode: SleepMode,
) -> Result<()> {
    let denied = InvocationError::new(ErrorCode::IllegalOperation);
    let supported = cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => true,
        _ => false,
    };
    if !supported {
        return Err(denied);
    }
    let busy = InvocationError::new(ErrorCode::ResourceBusy);
    let light = matches!(mode, SleepMode::Light);
    let offline = matches!(mode, SleepMode::Offline);
    if k.sched.reschedule || !k.sched.ready.is_empty(k.sched.domains.current) {
        return Err(busy);
    }
    unsafe {
        let alarm = wake_deadline(k, state)?;
        let wake = (*current).notification;
        if (!wake.is_null() && (*wake).pending) || irq::irqchip_pending::<C>(k.irq.lines) {
            return if offline { Err(busy) } else { Ok(()) };
        }
        k.context.timer.update(alarm.unwrap_or(Tick::MAX));
        let mut paused = Tick::ZERO;
        let mut enter = |k: &mut KernelState| {
            if !light {
                k.context.fp.save_owner();
            }
            if C::CPU_CAP.has_pmuv3 {
                k.context.pmu.pause();
            }
            let before = timer::counter();
            let status = if light {
                C::PSCI_CONDUIT.invoke(PsciFunction::Suspend, u64::from(state.parameter), 0, 0)
            } else {
                let function = if offline { PsciFunction::Off } else { PsciFunction::Suspend };
                let entry = k.topology.cpus[k.cpuid()].resume;
                resume::transition::<C>(&mut k.power.resume, entry, function, state.parameter)
            };
            if status < 0 {
                return Err(denied);
            }
            paused = timer::counter() - before;
            if status == 1 {
                // A restarting core must restore firmware mitigations before it continues
                // processing kernel and user state.
                if arch::check_ssbd::<C>().is_err() {
                    arch::__halt();
                }
                // The resume entry disabled CNTV. Keep software state in sync.
                k.context.timer = Timer::new();
                k.context.debug.reset();
                if C::CPU_CAP.has_pmuv3 {
                    k.context.pmu.reset();
                }
            } else if !light {
                k.context.timer.reset();
            }
            Ok(status)
        };
        let result = if light {
            if irq::irqchip_pending::<C>(k.irq.lines)
                || alarm.is_some_and(|deadline| deadline <= timer::counter())
            {
                Ok(0)
            } else {
                enter(k)
            }
        } else {
            irq::irqchip_suspend::<C>(k, state, offline, alarm.as_ref(), enter)
        };
        if C::CPU_CAP.has_pmuv3 {
            k.context.pmu.resume_core();
        }
        // The previous accounting timestamp is no later than firmware entry. Adding the suspended
        // duration cannot move it past firmware exit.
        k.sched.accounted_at += paused;
        k.syscall.restore_registers = true;
        k.sched.reschedule = true;
        result.map(|_| ())
    }
}
