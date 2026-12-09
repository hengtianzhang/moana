// SPDX-License-Identifier: Apache-2.0
//! 本核的系统调用、异常处理和线程调度出口。

use core::ptr;

use moa_boot::MAX_GIC_IRQS;
use moa_time::Tick;
use moa_uapi::{AnyObject, Cap, FaultLabel, MessageInfo, Reply, Syscall, Waitable};

use super::{TrapFrame, debug, fp, irq, mmu, regs, trap};
use crate::arch;
use crate::config::KernelConfig;
use crate::kernel::{KERNEL, KernelState};
use crate::object::{Tcb, TcbSlot, ThreadState, VSpaceCap};
use crate::syscall::{IpcPath, ReceivePath};

pub(super) extern "C" fn handle_interrupt<C: KernelConfig>(interrupted: *const TrapFrame) -> ! {
    // SAFETY: IRQ 入口已屏蔽异常，本核独占中断控制器和调度状态。
    unsafe {
        let mut kernel = KERNEL.fake_lock();
        let next = interrupt::<C>(&mut kernel, Tcb::current());
        // EL0 向量传入被打断的现场，EL1 向量传入空指针。记账、调度和 EOI 均已完成。
        if !next.is_null() && interrupted == &raw const (*next).frame {
            trap::return_to_current(next)
        }
        dispatch::<C>(&mut kernel, next)
    }
}

#[moa_sec_macros::trap]
pub(super) extern "C" fn handle_call<C: KernelConfig>(cap: Cap<AnyObject>, info: MessageInfo) -> ! {
    // SAFETY: SVC 入口已保存用户现场，当前核独占内核状态。
    unsafe {
        let mut kernel = KERNEL.fake_lock();
        let current = Tcb::current();
        let path = kernel.fast_call::<C>(current, cap.value(), info.value());
        finish_ipc::<C>(&mut kernel, current, &path, Syscall::Call)
    }
}

#[moa_sec_macros::trap]
pub(super) extern "C" fn handle_send<C: KernelConfig>(cap: Cap<AnyObject>) -> ! {
    // SAFETY: SVC 入口已保存用户现场，当前核独占内核状态。
    unsafe {
        let mut kernel = KERNEL.fake_lock();
        let current = Tcb::current();
        let path = kernel.fast_signal::<C>(current, cap.value());
        finish_ipc::<C>(&mut kernel, current, &path, Syscall::Send)
    }
}

#[inline(always)]
unsafe fn finish_ipc<C: KernelConfig>(
    kernel: &mut KernelState,
    current: *mut Tcb,
    path: &IpcPath,
    op: Syscall,
) -> ! {
    // SAFETY: 入口持有本核独占状态，能力槽和交接现场由对应的快速路径验证。
    unsafe {
        match *path {
            IpcPath::Handoff { next, badge, info, registers } => {
                handoff(kernel, next, badge, info, registers)
            },
            IpcPath::Resume => trap::return_to_current(current),
            IpcPath::Invoke(slot) => {
                kernel.handle_invocation::<C>(current, slot, op, regs::counter());
                finish_syscall::<C>(kernel, current)
            },
            IpcPath::Slow => slow::<C>(kernel, current),
        }
    }
}

#[moa_sec_macros::trap]
pub(super) extern "C" fn handle_reply_recv_call<C: KernelConfig>(
    src: Cap<Waitable>,
    info: MessageInfo,
    reply: Cap<Reply>,
) -> ! {
    unsafe {
        let mut k = KERNEL.fake_lock();
        let current = Tcb::current();
        if let Some((next, info, registers)) =
            k.fast_reply_recv(current, src.value(), info.value(), reply.value())
        {
            handoff(&mut k, next, 0, info, registers)
        }
        slow::<C>(&mut k, current)
    }
}

pub(super) extern "C" fn handle_other_syscall<C: KernelConfig>(
    cap: Cap<AnyObject>,
    _info: MessageInfo,
    number: u64,
) -> ! {
    // SAFETY: 只有用户 SVC 入口会分派到此处，现场和对象均由本核独占。
    unsafe {
        let mut kernel = KERNEL.fake_lock();
        let current = Tcb::current();
        match Syscall::try_from(number) {
            Some(
                op @ (Syscall::Recv | Syscall::TryRecv | Syscall::RecvCall | Syscall::TryRecvCall),
            ) => match kernel.fast_receive(current, cap.value(), op) {
                ReceivePath::Resume => trap::return_to_current(current),
                ReceivePath::Invoke { slot, reply_slot } => {
                    kernel.handle_receive::<C>(current, slot, reply_slot, op, regs::counter());
                    finish_syscall::<C>(&mut kernel, current)
                },
            },
            Some(Syscall::TrySend) => {
                let path = KernelState::fast_try_send(current, cap.value());
                finish_ipc::<C>(&mut kernel, current, &path, Syscall::TrySend)
            },
            _ => slow::<C>(&mut kernel, current),
        }
    }
}

unsafe fn slow<C: KernelConfig>(k: &mut KernelState, current: *mut Tcb) -> ! {
    unsafe {
        k.handle_syscall::<C>(current, regs::counter());
        finish_syscall::<C>(k, current)
    }
}

#[moa_sec_macros::trap]
pub(super) extern "C" fn handle_user_exception<C: KernelConfig>(class: u64, esr: u64) -> ! {
    if matches!(class, regs::ESR_EC_LEL_DABT | regs::ESR_EC_LEL_IABT) {
        let instruction = u64::from(class == regs::ESR_EC_LEL_IABT);
        // SAFETY: 异常入口已保存当前线程的现场，FAR 和 ESR 来自同一次中止。
        unsafe { fault::<C>(FaultLabel::Vm, &[regs::far_el1(), esr, instruction]) }
    }
    handle_non_vm_exception::<C>(class, esr)
}

// 浮点和调试异常需要额外的现场处理，避免在 VM 故障路径上为其保存寄存器。
#[inline(never)]
fn handle_non_vm_exception<C: KernelConfig>(class: u64, esr: u64) -> ! {
    // SAFETY: 用户异常入口已保存整数现场，当前 TCB 始终由本核独占。
    unsafe {
        match class {
            0x07 if fp::exception() => {},
            0x30 | 0x32 | 0x34 | 0x3c => {
                if let Some(details) = debug::exception(class, esr) {
                    fault::<C>(FaultLabel::Debug, &details);
                }
            },
            _ => fault::<C>(FaultLabel::UserException, &[esr, 0, 0]),
        }
        trap::return_to_user(Tcb::current(), mmu::KEEP_VSPACE)
    }
}

pub(super) extern "C" fn handle_user_serror() -> ! {
    if !regs::serror_can_resume() {
        arch::__halt();
    }
    // SAFETY: EL0 异常入口已屏蔽异常并保存当前线程的现场。
    unsafe { trap::return_to_user(Tcb::current(), mmu::KEEP_VSPACE) }
}

pub(crate) unsafe fn begin<C: KernelConfig>(thread: *mut Tcb) -> ! {
    let mut kernel = unsafe { KERNEL.fake_lock() };
    unsafe {
        kernel.sched.accounted_at = regs::counter();
        kernel.make_ready(thread);
        let thread = kernel.schedule(ptr::null_mut());
        kernel.context.fp.init_fp();
        kernel.context.timer.reset();
        arch::irqchip_set_masked::<C>(kernel.cpuid, u32::from(C::TIMER_INTID), false);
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

unsafe fn interrupt<C: KernelConfig>(kernel: &mut KernelState, current: *mut Tcb) -> *mut Tcb {
    // SAFETY: 异常入口和空闲轮询均已屏蔽 IRQ。
    unsafe {
        let ack = irq::irqchip_acknowledge::<C>();
        if ack.intid >= MAX_GIC_IRQS {
            return current;
        }
        let next = if ack.intid == u32::from(C::TIMER_INTID) {
            kernel.finish_schedule::<C>(current, regs::counter())
        } else {
            kernel.handle_irq::<C>(current, ack.intid, regs::counter())
        };
        // 定时器中断是电平触发。在 EOI 前移走已到期的比较值或关闭定时器。
        kernel.context.timer.update(kernel.next_deadline(next).unwrap_or(Tick::MAX));
        irq::irqchip_end::<C>(ack);
        next
    }
}

/// 短调用后仍由原线程运行时，其绝对截止点继续由本核定时器保证。
unsafe fn finish_syscall<C: KernelConfig>(kernel: &mut KernelState, thread: *mut Tcb) -> ! {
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
                        trap::return_to_current(thread)
                    }
                    dispatch::<C>(kernel, thread);
                }
            }
        }
        finish::<C>(kernel, thread)
    }
}

unsafe fn finish<C: KernelConfig>(kernel: &mut KernelState, current: *mut Tcb) -> ! {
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
        trap::return_to_user(next, install)
    }
}

/// 短 IPC 已验证接收方地址空间，双方沿用同一调度上下文和截止点。
#[inline(always)]
unsafe fn handoff(
    kernel: &mut KernelState,
    next: *mut Tcb,
    badge: u64,
    info: MessageInfo,
    registers: *const Tcb,
) -> ! {
    // SAFETY: 快速 IPC 已完成所有权交接，目标不同于发起调用的线程且其 ASID 有效。
    unsafe {
        let cap = VSpaceCap::unchecked_from((*next).cap(TcbSlot::VSpace));
        let ttbr = cap.mmu_value();
        let install = if kernel.context.active_mmu == ttbr { mmu::KEEP_VSPACE } else { ttbr };
        kernel.context.active_mmu = ttbr;
        Tcb::set_current(next);
        trap::return_to_ipc(next, badge, info, install, registers)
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

#[moa_sec_macros::trap]
unsafe fn fault<C: KernelConfig>(label: FaultLabel, details: &[u64; 3]) -> ! {
    unsafe {
        let mut k = KERNEL.fake_lock();
        let current = Tcb::current();
        let pc = (*current).frame.fault_ip();
        k.account::<C>(current, regs::counter());
        if (*current).state == ThreadState::Runnable {
            k.raise_exception(current, label, pc, details);
        }
        finish::<C>(&mut k, current)
    }
}
