// SPDX-License-Identifier: Apache-2.0
//! 本核中断交付、定时器重装与线程调度出口。

use core::ptr;

use moa_boot::MAX_GIC_IRQS;
use moa_time::Tick;

use super::exit;
use super::frame::TrapFrame;
use crate::arch::{irq, mmu, regs};
use crate::config::KernelConfig;
use crate::kernel::{KERNEL, KernelState};
use crate::object::{Tcb, TcbSlot, ThreadState, VSpaceCap};

pub(super) extern "C" fn handle_interrupt<C: KernelConfig>(interrupted: *const TrapFrame) -> ! {
    // SAFETY: IRQ 入口已屏蔽异常，本核独占中断控制器和调度状态。
    unsafe {
        let mut kernel = KERNEL.fake_lock();
        let next = interrupt::<C>(&mut kernel, Tcb::current());
        // EL0 向量传入被打断的现场，EL1 向量传入空指针。记账、调度和 EOI 均已完成。
        if !next.is_null() && interrupted == &raw const (*next).frame {
            exit::return_to_current(next)
        }
        dispatch::<C>(&mut kernel, next)
    }
}

pub(crate) unsafe fn begin<C: KernelConfig>(thread: *mut Tcb) -> ! {
    let mut kernel = unsafe { KERNEL.fake_lock() };
    unsafe {
        kernel.sched.accounted_at = regs::counter();
        kernel.make_ready(thread);
        let thread = kernel.schedule(ptr::null_mut());
        kernel.context.fp.init_fp();
        kernel.context.timer.reset();
        irq::irqchip_unmask::<C>(kernel.cpuid, u32::from(C::TIMER_INTID));
        let deadline = kernel.next_deadline(thread).unwrap_or(Tick::MAX);
        kernel.context.timer.update(deadline);
        dispatch::<C>(&mut kernel, thread)
    }
}

pub(crate) fn preemption_pending<C: KernelConfig>(kernel: &KernelState, current: *mut Tcb) -> bool {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: 此处只检查抢占条件，调用方先记录重试位置，调度出口再投递超时。
            let deadline = unsafe { kernel.next_deadline(current) };
            irq::irqchip_pending::<C>()
                || deadline.is_some_and(|d| regs::counter() >= d)
        }
        _ => { let _ = (kernel, current, &C::IRQCHIP); unreachable!() }
    }
}

#[inline(always)]
unsafe fn interrupt<C: KernelConfig>(kernel: &mut KernelState, current: *mut Tcb) -> *mut Tcb {
    // SAFETY: 异常入口和空闲轮询均已屏蔽 IRQ。
    unsafe {
        let ack = irq::irqchip_acknowledge::<C>();
        if ack.intid >= MAX_GIC_IRQS {
            return current;
        }
        let now = regs::counter();
        kernel.account::<C>(current, now);
        let masked = if ack.intid != u32::from(C::TIMER_INTID)
            && let Some(&state) = kernel.irq.lines.get(ack.intid as usize)
        {
            let masked = irq::irqchip_mask::<C>(kernel.cpuid, ack.intid);
            kernel.notify_irq(state);
            masked
        } else {
            None
        };
        let next = kernel.schedule_accounted::<C>(current, now);
        // 定时器中断是电平触发。在 EOI 前移走已到期的比较值或关闭定时器。
        kernel.context.timer.update(kernel.next_deadline(next).unwrap_or(Tick::MAX));
        // 屏蔽写与通知和调度重叠。在 EOI 前确认屏蔽完成。
        irq::irqchip_end::<C>(ack, masked.as_ref());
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
        if !kernel.sched.reschedule
            && !thread.is_null()
            && (*thread).state == ThreadState::Runnable
            && !(*thread).queued
            && (*thread).yield_to.is_null()
            && kernel.sched.pending_yields == 0
            && (*thread).domain == kernel.sched.domains.current
            && kernel.highest_priority((*thread).priority)
            && let Some(sc) = (*thread).sc.as_ref()
            && sc.refills.is_configured()
        {
            let head = sc.refills.front();
            if head.ready <= kernel.sched.accounted_at {
                let deadline = kernel.sched.deadline_with_budget(head.amount);
                if deadline == Tick::MAX || deadline > kernel.sched.accounted_at {
                    kernel.context.timer.update(deadline);
                    if !kernel.syscall.restore_registers {
                        exit::return_to_current(thread)
                    }
                    dispatch::<C>(kernel, thread);
                }
            }
        }
        finish::<C>(kernel, thread)
    }
}

pub(super) unsafe fn finish<C: KernelConfig>(kernel: &mut KernelState, current: *mut Tcb) -> ! {
    unsafe {
        let next = kernel.finish_schedule::<C>(current, regs::counter());
        kernel.context.timer.update(kernel.next_deadline(next).unwrap_or(Tick::MAX));
        dispatch::<C>(kernel, next)
    }
}

/// 无可运行线程时等待中断，然后安装所选线程及其地址空间。
unsafe fn dispatch<C: KernelConfig>(kernel: &mut KernelState, mut next: *mut Tcb) -> ! {
    unsafe {
        while next.is_null() {
            Tcb::set_current(ptr::null_mut());
            wait_irq();
            next = interrupt::<C>(kernel, ptr::null_mut());
        }
        let ttbr = selected_ttbr(kernel, next);
        let install = if kernel.context.active_mmu == ttbr { mmu::KEEP_VSPACE } else { ttbr };
        kernel.context.active_mmu = ttbr;
        if Tcb::current() != next {
            Tcb::set_current(next);
        }
        exit::return_to_user(next, install)
    }
}

unsafe fn selected_ttbr(kernel: &KernelState, thread: *mut Tcb) -> u64 {
    // SAFETY: 被选中线程在本核存活，页表须仍与其 ASID 关联。
    let cap = unsafe { (*thread).cap(TcbSlot::VSpace) };
    if kernel.valid_vspace(cap) {
        // SAFETY: valid_vspace 已验证能力类型和根页表登记。
        let vspace = unsafe { VSpaceCap::unchecked_from(cap) };
        vspace.mmu_value()
    } else {
        kernel.vm.empty_mmu
    }
}

fn wait_irq() {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            moa_barrier::system_complete();
            // SAFETY: idle 保持 DAIF 屏蔽，从 WFI 唤醒后显式确认 pending IRQ。
            unsafe { core::arch::asm!("wfi", options(nostack, preserves_flags)) }
        }
        _ => unreachable!(),
    }
}
