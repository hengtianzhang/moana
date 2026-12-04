// SPDX-License-Identifier: Apache-2.0
//! 本核启动和异常返回共用的调度出口。
use core::ptr;

use moa_time::Tick;
use moa_uapi::{FaultLabel, MessageInfo};

#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
use super::gic::Gic;
use super::timer::{disable_timer, program_timer};
use super::{TrapFrame, regs, trap, ttbr0_value};
use crate::config::{IrqchipConfig, KernelConfig};
use crate::syscall::{KernelEntry, Tcb, TcbSlot, ThreadState};

pub(crate) unsafe fn begin<C: KernelConfig>(thread: *mut Tcb, spis: &[u16]) -> ! {
    let mut kernel = unsafe { KernelEntry::<C>::new() };
    for entry in &mut kernel.irq.lines[32..C::IRQCHIP.irq_count() as usize] {
        entry.reserved = true;
    }
    for &irq in spis {
        kernel.irq.lines[usize::from(irq)].reserved = false;
    }
    kernel.irq.lines[usize::from(C::TIMER_INTID)].reserved = true;
    unsafe {
        kernel.sched.now = regs::cntvct_el0();
        kernel.make_ready(thread);
        let thread = kernel.schedule();
        #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
        {
            kernel.context.fp.init_fp();
            kernel.irq.gic.mask_irq::<C>(u32::from(C::TIMER_INTID), false);
        }
        update_timer(kernel.next_deadline().as_ref());
        restore(kernel, thread)
    }
}

/// # Safety
/// 调用方须屏蔽异常并独占本核虚拟定时器。
pub(super) unsafe fn update_timer(deadline: Option<&Tick>) {
    // SAFETY: 两种操作均只访问调用方独占的本核定时器。
    unsafe {
        match deadline {
            Some(deadline) => program_timer(*deadline),
            None => disable_timer(),
        }
    }
}

pub(crate) fn preemption_pending<C: KernelConfig, const RAM_BASE: u64>(
    kernel: &mut KernelEntry<'_, C, RAM_BASE>,
) -> bool {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: 此处只检查抢占条件，调用方先记录重试位置，调度出口再投递超时。
            let deadline = unsafe { kernel.next_deadline() };
            Gic::pending::<C>()
                || deadline.is_some_and(|d| Tick::from(regs::cntvct_el0()) >= d)
        }
        _ => { let _ = kernel; unreachable!() }
    }
}

fn acknowledge(config: &IrqchipConfig) -> (u32, u32) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: 异常入口已屏蔽 IRQ，或 idle 正在屏蔽 IRQ 的状态下轮询。
            unsafe { Gic::acknowledge(config) }
        }
        _ => { let _ = config; unreachable!() }
    }
}

unsafe fn interrupt<C: KernelConfig>(kernel: &mut KernelEntry<'_, C>) -> *mut Tcb {
    let (ack, irq) = acknowledge(&C::IRQCHIP);
    if irq >= 1020 {
        return kernel.current();
    }
    unsafe {
        let next = if irq == u32::from(C::TIMER_INTID) {
            disable_timer();
            kernel.tick(regs::cntvct_el0())
        } else {
            kernel.handle_irq(irq, regs::cntvct_el0())
        };
        #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
        Gic::end::<C>(ack);
        let _ = ack;
        update_timer(kernel.next_deadline().as_ref());
        next
    }
}

pub(super) unsafe fn irq<C: KernelConfig>(interrupted: *const TrapFrame) -> ! {
    unsafe {
        let mut kernel = KernelEntry::<C>::new();
        let next = interrupt(&mut kernel);
        // EL0 向量传入被打断的现场，EL1 向量传入空指针。记账、调度和 EOI 均已完成。
        if !next.is_null() && interrupted == &raw const (*next).frame {
            kernel.resume_current()
        }
        restore(kernel, next)
    }
}

/// 短调用后仍由原线程运行时，其绝对截止点继续由本核定时器保证。
pub(super) unsafe fn finish_syscall<C: KernelConfig>(kernel: KernelEntry<'_, C>) -> ! {
    // SAFETY: 入口已经按当前时间结算预算并保存现场；本核独占所有队列。
    unsafe {
        let thread = kernel.current();
        if !kernel.sched.reschedule
            && !thread.is_null()
            && (*thread).state == ThreadState::Runnable
            && !(*thread).queued
            && (*thread).yield_to.is_null()
            && kernel.sched.pending_yields == 0
            && (*thread).domain == kernel.sched.domain
            && kernel.highest_priority((*thread).priority)
            && !(*thread).sc.is_null()
            && (*(*thread).sc).ready(kernel.sched.now)
        {
            let deadline = kernel.next_deadline();
            if deadline.is_none_or(|d| d > Tick::from(kernel.sched.now)) {
                update_timer(deadline.as_ref());
                if !kernel.syscall.restore_registers {
                    kernel.resume_current()
                }
                restore(kernel, thread);
            }
        }
        finish(kernel)
    }
}

pub(super) unsafe fn finish<C: KernelConfig>(mut kernel: KernelEntry<'_, C>) -> ! {
    unsafe {
        let next = kernel.finish_schedule(regs::cntvct_el0());
        update_timer(kernel.next_deadline().as_ref());
        restore(kernel, next)
    }
}

pub(super) unsafe fn restore<C: KernelConfig>(
    mut kernel: KernelEntry<'_, C>,
    mut next: *mut Tcb,
) -> ! {
    unsafe {
        while next.is_null() {
            Tcb::set_current(ptr::null_mut());
            wait_irq();
            next = interrupt(&mut kernel);
        }
        let ttbr = selected_ttbr(&kernel, next);
        let install = if kernel.context.active_ttbr0 == ttbr { trap::KEEP_TTBR0 } else { ttbr };
        kernel.context.active_ttbr0 = ttbr;
        if Tcb::current() != next {
            Tcb::set_current(next);
        }
        kernel.unlock();
        trap::restore_thread(install)
    }
}

/// 短 IPC 已验证接收方地址空间，双方沿用同一调度上下文和截止点。
#[inline(always)]
pub(super) unsafe fn handoff<C: KernelConfig>(
    mut kernel: KernelEntry<'_, C>,
    badge: u64,
    info: MessageInfo,
    registers: *const Tcb,
) -> ! {
    // SAFETY: 快速 IPC 已完成所有权交接，目标不同于发起调用的线程且其 ASID 有效。
    unsafe {
        let next = kernel.current();
        let cap = (*next).cap(TcbSlot::VSpace);
        let ttbr = ttbr0_value(cap.address(), cap.mapping().asid());
        let install = if kernel.context.active_ttbr0 == ttbr { trap::KEEP_TTBR0 } else { ttbr };
        kernel.context.active_ttbr0 = ttbr;
        Tcb::set_current(next);
        kernel.unlock();
        trap::restore_ipc(badge, info, install, registers)
    }
}

unsafe fn selected_ttbr<C: KernelConfig>(kernel: &KernelEntry<'_, C>, thread: *mut Tcb) -> u64 {
    // SAFETY: 被选中线程在本核存活，页表须仍与其 ASID 关联。
    let cap = unsafe { (*thread).cap(TcbSlot::VSpace) };
    if kernel.valid_vspace(cap) {
        ttbr0_value(cap.address(), cap.mapping().asid())
    } else {
        kernel.vm.empty_root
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

pub(super) unsafe fn fault<C: KernelConfig>(label: FaultLabel, details: &[u64; 3]) -> ! {
    unsafe {
        let mut k = KernelEntry::<C>::new();
        let pc = (*k.current()).frame.fault_ip();
        k.account(regs::cntvct_el0());
        if (*k.current()).state == ThreadState::Runnable {
            k.raise_exception(label, pc, details);
        }
        finish(k)
    }
}
