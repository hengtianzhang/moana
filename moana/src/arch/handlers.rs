// SPDX-License-Identifier: Apache-2.0
//! 向量入口分派到本核的 IPC、异常和调度逻辑。

use moa_uapi::{AnyObject, Cap, FaultLabel, MessageInfo, Reply, Syscall, Waitable};

use super::{TrapFrame, debug, dispatch, regs, trap};
use crate::config::KernelConfig;
use crate::halt;
#[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
use crate::kernel::KERNEL;
use crate::syscall::{IpcPath, KernelEntry};

pub(super) extern "C" fn handle_interrupt<C: KernelConfig>(interrupted: *const TrapFrame) -> ! {
    unsafe { dispatch::irq::<C>(interrupted) }
}

pub(super) extern "C" fn handle_data_fault<C: KernelConfig>() -> ! {
    unsafe { dispatch::fault::<C>(FaultLabel::Vm, [regs::far_el1(), regs::esr_el1(), 0]) }
}

pub(super) extern "C" fn handle_instruction_fault<C: KernelConfig>() -> ! {
    unsafe { dispatch::fault::<C>(FaultLabel::Vm, [regs::far_el1(), regs::esr_el1(), 1]) }
}

#[moa_sec_macros::trap]
pub(super) extern "C" fn handle_syscall_fastpath_call<C: KernelConfig>(
    cap: Cap<AnyObject>,
    info: MessageInfo,
) -> ! {
    unsafe {
        let mut k = KernelEntry::<C>::new();
        match k.fast_call(cap.value(), info.value()) {
            IpcPath::Handoff { badge, info, registers } => {
                dispatch::handoff(k, badge, info, registers)
            },
            IpcPath::Resume => k.resume_current(),
            IpcPath::Invoke(slot) => {
                k.handle_invocation(slot, Syscall::Call, regs::cntvct_el0());
                dispatch::finish_syscall(k)
            },
            IpcPath::Slow => slow(k),
        }
    }
}

#[moa_sec_macros::trap]
pub(super) extern "C" fn handle_syscall_fastpath_signal<C: KernelConfig>(
    cap: Cap<AnyObject>,
    _info: MessageInfo,
) -> ! {
    unsafe {
        let mut kernel = KernelEntry::<C>::new();
        match kernel.fast_signal(cap.value()) {
            IpcPath::Resume => kernel.resume_current(),
            IpcPath::Invoke(slot) => {
                kernel.handle_invocation(slot, Syscall::Send, regs::cntvct_el0());
                dispatch::finish_syscall(kernel)
            },
            IpcPath::Handoff { badge, info, registers } => {
                dispatch::handoff(kernel, badge, info, registers)
            },
            IpcPath::Slow => slow(kernel),
        }
    }
}

#[moa_sec_macros::trap]
pub(super) extern "C" fn handle_syscall_fastpath_reply_recv_call<C: KernelConfig>(
    src: Cap<Waitable>,
    info: MessageInfo,
    reply: Cap<Reply>,
) -> ! {
    unsafe {
        let mut k = KernelEntry::<C>::new();
        if let Some((info, registers)) = k.fast_reply_recv(src.value(), info.value(), reply.value())
        {
            dispatch::handoff(k, 0, info, registers)
        }
        slow(k)
    }
}

pub(super) extern "C" fn handle_syscall_slowpath<C: KernelConfig>(
    cap: Cap<AnyObject>,
    _info: MessageInfo,
    number: u64,
) -> ! {
    // SAFETY: 只有用户 SVC 入口会分派到此处，现场和对象均由本核独占。
    unsafe {
        let mut kernel = KernelEntry::<C>::new();
        let handled = match Syscall::try_from(number) {
            Some(
                op @ (Syscall::Recv | Syscall::TryRecv | Syscall::RecvCall | Syscall::TryRecvCall),
            ) => kernel.fast_receive(cap.value(), op),
            Some(Syscall::TrySend) => kernel.fast_try_send(cap.value()),
            _ => false,
        };
        if handled {
            kernel.resume_current()
        }
        slow(kernel)
    }
}

unsafe fn slow<C: KernelConfig>(mut k: KernelEntry<'_, C>) -> ! {
    unsafe {
        k.handle_syscall(regs::cntvct_el0());
        dispatch::finish_syscall(k)
    }
}

pub(super) extern "C" fn handle_user_exception<C: KernelConfig>() -> ! {
    let esr = regs::esr_el1();
    let class = esr >> regs::ESR_EC_SHIFT;
    // SAFETY: 用户异常入口已保存整数现场，当前 TCB 始终由本核独占。
    unsafe {
        #[cfg(all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat"))]
        if class == 0x07 && KERNEL.fake_lock().context.fp.fault() {
            trap::restore_user_context()
        }
        if matches!(class, 0x30 | 0x32 | 0x34 | 0x3c) {
            if let Some(details) = debug::exception(class) {
                dispatch::fault::<C>(FaultLabel::Debug, details);
            }
            trap::restore_user_context()
        }
    }
    unsafe { dispatch::fault::<C>(FaultLabel::UserException, [esr, 0, 0]) }
}

pub(super) extern "C" fn handle_user_serror() -> ! {
    if !regs::serror_can_resume() {
        halt::halt();
    }
    // SAFETY: EL0 异常入口已屏蔽异常并保存当前线程的现场。
    unsafe { trap::restore_user_context() }
}
