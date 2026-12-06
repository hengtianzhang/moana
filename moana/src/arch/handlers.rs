// SPDX-License-Identifier: Apache-2.0
//! 向量入口分派到本核的 IPC、异常和调度逻辑。

use moa_uapi::{AnyObject, Cap, FaultLabel, MessageInfo, Reply, Syscall, Waitable};

use super::{TrapFrame, debug, dispatch, regs, trap};
use crate::config::KernelConfig;
use crate::halt;
use crate::kernel::{KERNEL, KernelState, Tcb};
use crate::mmap::RAM_VIRT_BASE;
use crate::syscall::IpcPath;

pub(super) extern "C" fn handle_interrupt<C: KernelConfig>(interrupted: *const TrapFrame) -> ! {
    unsafe { dispatch::irq::<C>(interrupted) }
}

#[moa_sec_macros::trap]
pub(super) extern "C" fn handle_call<C: KernelConfig>(cap: Cap<AnyObject>, info: MessageInfo) -> ! {
    // SAFETY: SVC 入口已保存用户现场，当前核独占内核状态。
    unsafe {
        let mut kernel = KERNEL.fake_lock();
        let current = Tcb::current();
        let path = kernel.fast_call::<C, RAM_VIRT_BASE>(current, cap.value(), info.value());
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
                dispatch::handoff(kernel, next, badge, info, registers)
            },
            IpcPath::Resume => trap::return_to_current(current),
            IpcPath::Invoke(slot) => {
                kernel.handle_invocation::<C, RAM_VIRT_BASE>(current, slot, op, regs::cntvct_el0());
                dispatch::finish_syscall::<C>(kernel, current)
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
            dispatch::handoff(&mut k, next, 0, info, registers)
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
        let handled = match Syscall::try_from(number) {
            Some(
                op @ (Syscall::Recv | Syscall::TryRecv | Syscall::RecvCall | Syscall::TryRecvCall),
            ) => kernel.fast_receive(current, cap.value(), op),
            Some(Syscall::TrySend) => KernelState::fast_try_send(current, cap.value()),
            _ => false,
        };
        if handled {
            trap::return_to_current(current)
        }
        slow::<C>(&mut kernel, current)
    }
}

unsafe fn slow<C: KernelConfig>(k: &mut KernelState, current: *mut Tcb) -> ! {
    unsafe {
        k.handle_syscall::<C, RAM_VIRT_BASE>(current, regs::cntvct_el0());
        dispatch::finish_syscall::<C>(k, current)
    }
}

pub(super) extern "C" fn handle_user_exception<C: KernelConfig>(class: u64, esr: u64) -> ! {
    if matches!(class, regs::ESR_EC_LEL_DABT | regs::ESR_EC_LEL_IABT) {
        let instruction = u64::from(class == regs::ESR_EC_LEL_IABT);
        // SAFETY: 异常入口已保存当前线程的现场，FAR 和 ESR 来自同一次中止。
        unsafe { dispatch::fault::<C>(FaultLabel::Vm, &[regs::far_el1(), esr, instruction]) }
    }
    handle_non_vm_exception::<C>(class, esr)
}

// 浮点和调试异常需要额外的现场处理，避免在 VM 故障路径上为其保存寄存器。
#[inline(never)]
fn handle_non_vm_exception<C: KernelConfig>(class: u64, esr: u64) -> ! {
    // SAFETY: 用户异常入口已保存整数现场，当前 TCB 始终由本核独占。
    unsafe {
        match class {
            #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
            0x07 if KERNEL.fake_lock().context.fp.fault() => {},
            0x30 | 0x32 | 0x34 | 0x3c => {
                if let Some(details) = debug::exception(class, esr) {
                    dispatch::fault::<C>(FaultLabel::Debug, &details);
                }
            },
            _ => dispatch::fault::<C>(FaultLabel::UserException, &[esr, 0, 0]),
        }
        trap::return_to_user(trap::KEEP_TTBR0)
    }
}

pub(super) extern "C" fn handle_user_serror() -> ! {
    if !regs::serror_can_resume() {
        halt::halt();
    }
    // SAFETY: EL0 异常入口已屏蔽异常并保存当前线程的现场。
    unsafe { trap::return_to_user(trap::KEEP_TTBR0) }
}
