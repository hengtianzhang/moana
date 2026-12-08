// SPDX-License-Identifier: Apache-2.0
//! DAIF 屏蔽期间执行本核电源转换，两条恢复路径共用同一调度出口。

use moa_time::Tick;
use moa_uapi::{ErrorCode, PowerControlOp};

use super::irq::SpiBank;
use super::resume::Resume;
use crate::config::{KernelConfig, SuspendState};
use crate::kernel::KernelState;
use crate::object::Tcb;
use crate::syscall::{InvocationError, Result};

/// 掉电期间保存的处理器和分发器现场。
#[derive(Debug)]
#[repr(C)]
pub(crate) struct PowerState {
    pub(crate) spi_save: &'static mut [SpiBank],
    pub(crate) resume: Resume,
}

impl PowerState {
    pub(crate) const fn new() -> Self {
        Self { spi_save: &mut [], resume: Resume::new() }
    }
}

cfg_select! {
    all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
        use moa_boot::PsciFunction;

        use super::{handler, irq, regs, resume};

        /// 在进入固件前按板级退出时延为释放队列和域切换预留时间。
        unsafe fn wake_deadline(
            k: &KernelState,
            state: &SuspendState,
        ) -> Result<Option<Tick>> {
            unsafe {
                // 执行预算只在运行时消耗。释放队列和域窗口须由能唤醒本核的计时器保证。
                let mut wall = k.sched.domains.deadline;
                if !k.sched.release.waiting.head.is_null() {
                    wall = wall.min((*k.sched.release.waiting.head).release_at);
                }
                if wall != Tick::MAX && !state.timer_wakes {
                    return Err(InvocationError::new(ErrorCode::ResourceBusy));
                }
                let alarm = (wall != Tick::MAX).then(|| wall.saturating_sub(state.exit_ticks));
                if alarm.is_some_and(|d| d <= regs::counter()) {
                    return Err(InvocationError::new(ErrorCode::ResourceBusy));
                }
                Ok(alarm)
            }
        }
    }
    _ => {}
}

pub(crate) unsafe fn sleep<C: KernelConfig>(
    k: &mut KernelState,
    current: *mut Tcb,
    op: PowerControlOp,
) -> Result<()> {
    let denied = InvocationError::new(ErrorCode::IllegalOperation);
    let state = match op {
        PowerControlOp::SuspendLight => C::LIGHT_SLEEP.as_ref().ok_or(denied)?,
        PowerControlOp::SuspendDeep => C::DEEP_SLEEP.as_ref().ok_or(denied)?,
        PowerControlOp::Offline => &SuspendState {
            parameter: 0,
            exit_ticks: Tick::ZERO,
            timer_wakes: false,
            quiesce_gic: true,
            save_distributor: false,
        },
        _ => return Err(denied),
    };
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            let busy = InvocationError::new(ErrorCode::ResourceBusy);
            let offline = op == PowerControlOp::Offline;
            let light = op == PowerControlOp::SuspendLight;
            if k.sched.reschedule || k.sched.ready.groups[usize::from(k.sched.domains.current)] != 0 {
                return Err(busy);
            }
            unsafe {
                let alarm = wake_deadline(k, state)?;
                let wake = (*current).notification;
                if (!wake.is_null() && (*wake).pending) || irq::pending::<C>() {
                    return if offline { Err(busy) } else { Ok(()) };
                }
                handler::update_timer(alarm.as_ref());
                let mut paused = Tick::ZERO;
                let result = irq::suspend::<C>(k, state, op, alarm.as_ref(), |k| {
                    if !light {
                        k.context.fp.save_owner();
                    }
                    let before = regs::counter();
                    let status = if light {
                        C::PSCI_CONDUIT.invoke(PsciFunction::Suspend, u64::from(state.parameter), 0, 0)
                    } else {
                        let function = if offline { PsciFunction::Off } else { PsciFunction::Suspend };
                        let entry = k.topology.cpus[k.cpuid].resume;
                        resume::transition::<C>(&mut k.power.resume, entry, function, state.parameter)
                    };
                    if status < 0 {
                        return Err(denied);
                    }
                    paused = regs::counter().saturating_sub(before);
                    if status == 1 {
                        super::reset_debug(k.context.debug.slot_counts);
                        k.context.debug.slots = 0;
                        k.context.debug.step = false;
                    }
                    Ok(status)
                });
                k.sched.accounted_at = k.sched.accounted_at.saturating_add(paused);
                k.account::<C>(current, regs::counter());
                handler::update_timer(k.next_deadline(current).as_ref());
                k.syscall.restore_registers = true;
                k.sched.reschedule = true;
                result.map(|_| ())
            }
        }
        _ => {
            let _ = (k, current, state);
            Err(denied)
        }
    }
}
