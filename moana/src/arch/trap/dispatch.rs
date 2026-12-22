// SPDX-License-Identifier: Apache-2.0
//! 本核中断交付、定时器重装与线程调度出口。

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

    // SAFETY: IRQ 入口已屏蔽异常，本核独占中断控制器和调度状态。
    unsafe {
        let mut kernel = KERNEL.fake_lock();
        // EL0 IRQ 检查入口保存的 ELR_EL1。用户跳转的目标地址可能位于 TTBR1 一侧。
        if C::CPU_CAP.has_mitigation_v2
            && !current.is_null()
            && (*current).frame.user.pc & TTBR_SELECT_BIT != 0
        {
            kernel.errata.harden_branch_predictor::<C>();
        }
        let next = interrupt::<C>(&mut kernel, current);
        // EL0 向量传入被打断的线程，EL1 空闲入口传入空指针。
        if !next.is_null() && current == next {
            exit::return_to_current(next)
        }
        dispatch::<C>(&mut kernel, current, next)
    }
}

/// 初始化调度定时器，开始运行首个线程。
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
    // SAFETY: 启动已初始化中断接口，当前线程和 IRQ 表由本核独占。
    unsafe {
        irq::irqchip_pending::<C>(kernel.irq.lines) || {
            let deadline = kernel.next_deadline(current);
            deadline != Tick::MAX && timer::counter() >= deadline
        }
    }
}

#[inline(always)]
unsafe fn interrupt<C: KernelConfig>(kernel: &mut KernelState, current: *mut Tcb) -> *mut Tcb {
    // SAFETY: 异常入口和空闲轮询均已屏蔽 IRQ。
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
        // 定时器中断是电平触发。去激活前移走已到期的比较值或关闭定时器。
        kernel.context.timer.update(deadline);
        if end_interrupt {
            // CNTV 更新已完成指令同步，GICv3 通过系统寄存器去激活。
            if !timer_irq || matches!(C::IRQCHIP, IrqchipConfig::GicV2(_)) {
                moa_barrier::system_complete();
            }
            irq::irqchip_end::<C>(ack.token);
        }
        next
    }
}

/// 短调用后仍由原线程运行时，其绝对截止点继续由本核定时器保证。
pub(super) unsafe fn finish_syscall<C: KernelConfig>(
    kernel: &mut KernelState,
    thread: *mut Tcb,
) -> ! {
    // SAFETY: 入口已经按当前时间结算预算并保存现场；本核独占所有队列。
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

/// 无可运行线程时等待中断，然后安装所选线程及其地址空间。
unsafe fn dispatch<C: KernelConfig>(
    kernel: &mut KernelState,
    mut current: *mut Tcb,
    mut next: *mut Tcb,
) -> ! {
    // SAFETY: current 是调用方在入口取得的线程，进入空闲后本核不再持有当前线程。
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
            // SAFETY: idle 保持 DAIF 屏蔽，从 WFI 唤醒后显式确认 pending IRQ。
            unsafe { core::arch::asm!("wfi", options(nostack, preserves_flags)) }
        },
        _ => unreachable!(),
    }
}
