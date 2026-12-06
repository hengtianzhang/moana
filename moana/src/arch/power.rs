// SPDX-License-Identifier: Apache-2.0
//! DAIF 屏蔽期间执行本核电源转换，两条恢复路径共用同一调度出口。

use moa_boot::PsciFunction;
use moa_time::Tick;
use moa_uapi::{ErrorCode, PowerControlOp};

use super::gic::{Gic, LocalState};
use super::{gic, handler, regs, resume};
use crate::arch::RAM_VIRT_BASE;
use crate::config::{KernelConfig, SuspendState};
use crate::kernel::KernelState;
use crate::object::Tcb;
use crate::syscall::InvocationError;

/// 在进入固件前按板级退出时延为释放队列和域切换预留时间。
unsafe fn wake_deadline(
    k: &KernelState,
    state: &SuspendState,
) -> Result<Option<Tick>, InvocationError> {
    unsafe {
        // 执行预算只在运行时消耗。释放队列和域窗口须由能唤醒本核的计时器保证。
        let mut wall = k.sched.domain_deadline;
        if !k.sched.release.head.is_null() {
            wall = wall.min((*k.sched.release.head).release_at);
        }
        if wall != u64::MAX && !state.timer_wakes {
            return Err(InvocationError::new(ErrorCode::ResourceBusy));
        }
        let alarm = (wall != u64::MAX).then(|| Tick::from(wall.saturating_sub(state.exit_ticks)));
        if alarm.is_some_and(|d| d <= Tick::from(regs::cntvct_el0())) {
            return Err(InvocationError::new(ErrorCode::ResourceBusy));
        }
        Ok(alarm)
    }
}

pub(crate) unsafe fn sleep<C: KernelConfig>(
    k: &mut KernelState,
    current: *mut Tcb,
    op: PowerControlOp,
) -> Result<(), InvocationError> {
    let denied = InvocationError::new(ErrorCode::IllegalOperation);
    let busy = InvocationError::new(ErrorCode::ResourceBusy);
    let offline = op == PowerControlOp::Offline;
    let light = op == PowerControlOp::SuspendLight;
    let state = match op {
        PowerControlOp::SuspendLight => C::LIGHT_SLEEP.as_ref().ok_or(denied)?,
        PowerControlOp::SuspendDeep => C::DEEP_SLEEP.as_ref().ok_or(denied)?,
        PowerControlOp::Offline => &SuspendState {
            parameter: 0,
            exit_ticks: 0,
            timer_wakes: false,
            quiesce_gic: true,
            save_distributor: false,
        },
        _ => return Err(denied),
    };
    if k.sched.reschedule || k.sched.ready_groups[usize::from(k.sched.domain)] != 0 {
        return Err(busy);
    }
    unsafe {
        let alarm = wake_deadline(k, state)?;
        let wake = (*current).notification;
        if (!wake.is_null() && (*wake).pending) || Gic::pending::<C>() {
            return if offline { Err(busy) } else { Ok(()) };
        }
        handler::update_timer(alarm.as_ref());
        // 只屏蔽路由给本核且原本打开的 SPI。其余核继续独立处理自己的中断。
        let mut masked = [0u32; 32];
        if offline {
            for irq in 32..C::IRQCHIP.irq_count() {
                if k.irq.spi_is_routed(irq as usize) && gic::enabled::<C>(irq as usize) {
                    masked[irq as usize / 32] |= 1 << (irq % 32);
                    k.irq.gic.mask_irq::<C>(irq, true);
                }
            }
        }
        let local = (!light).then(|| LocalState::save::<C>(&k.irq.gic));
        let dist = state.save_distributor.then(|| gic::distributor_save::<C>(k.power.spi_save));
        let mut paused = 0;
        let interrupted =
            Gic::pending::<C>() || alarm.is_some_and(|d| d <= Tick::from(regs::cntvct_el0()));
        let quiesce = local.as_ref().filter(|_| state.quiesce_gic && !interrupted);
        let result = if interrupted {
            if offline { Err(busy) } else { Ok(0) }
        } else if quiesce.is_some_and(|local| !local.quiesce::<C>(&k.irq.gic)) {
            Err(busy)
        } else {
            if !light {
                k.context.fp.save_owner();
            }
            let before = regs::cntvct_el0();
            let status = if light {
                C::PSCI_CONDUIT.invoke(PsciFunction::Suspend, u64::from(state.parameter), 0, 0)
            } else {
                let function = if offline { PsciFunction::Off } else { PsciFunction::Suspend };
                let entry = k.topology.cpus[k.topology.cpuid].resume;
                resume::transition::<C>(&mut k.power.resume, entry, function, state.parameter)
            };
            if status < 0 {
                Err(denied)
            } else {
                paused = regs::cntvct_el0().saturating_sub(before);
                Ok(status)
            }
        };
        if matches!(result, Ok(1)) {
            super::reset_debug(k.context.debug.slot_counts);
            k.context.debug.slots = 0;
            k.context.debug.step = false;
            if let Some(control) = dist {
                gic::distributor_restore::<C>(k.power.spi_save, control);
            }
        }
        if let Some(local) = &local
            && (quiesce.is_some() || matches!(result, Ok(1)))
        {
            local.restore::<C>(&k.irq.gic);
        }
        for (bank, bits) in (0u32..).zip(masked.iter().copied()).filter(|(_, bits)| *bits != 0) {
            let mut bits = bits;
            while bits != 0 {
                k.irq.gic.mask_irq::<C>(bank * 32 + bits.trailing_zeros(), false);
                bits &= bits - 1;
            }
        }
        k.sched.now = k.sched.now.saturating_add(paused);
        k.account::<C, RAM_VIRT_BASE>(current, regs::cntvct_el0());
        handler::update_timer(k.next_deadline(current).as_ref());
        k.syscall.restore_registers = true;
        k.sched.reschedule = true;
        result.map(|_| ())
    }
}
