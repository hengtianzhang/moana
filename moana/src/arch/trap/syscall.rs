// SPDX-License-Identifier: Apache-2.0
//! SVC 入口、IPC 快速交接和系统调用回退。

use moa_uapi::{AnyObject, Cap, MessageInfo, Reply, Syscall, Waitable};

use super::dispatch::finish_syscall;
use super::{TrapFrame, exit};
use crate::arch::timer;
use crate::config::KernelConfig;
use crate::kernel::{KERNEL, KernelState};
use crate::object::Tcb;
use crate::syscall::{IpcHandoff, IpcPath};

#[moa_sec_macros::trap]
pub(super) extern "C" fn handle_call<C: KernelConfig>(cap: Cap<AnyObject>, info: MessageInfo) -> ! {
    // SAFETY: SVC 入口已保存通用寄存器，当前核独占内核状态。
    unsafe {
        let mut kernel = KERNEL.fake_lock();
        let current = Tcb::current();
        let path = kernel.fast_call::<C>(current, cap.value(), info.value());
        finish_ipc::<C>(&mut kernel, current, &path, Syscall::Call)
    }
}

#[moa_sec_macros::trap]
pub(super) extern "C" fn handle_send<C: KernelConfig>(cap: Cap<AnyObject>) -> ! {
    // SAFETY: SVC 入口已保存通用寄存器，当前核独占内核状态。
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
            IpcPath::Handoff(ref ipc) => handoff(kernel, current, ipc),
            IpcPath::Resume => exit::return_to_current(current),
            IpcPath::Invoke(slot) => {
                TrapFrame::save_user_system(&raw mut (*current).frame);
                kernel.handle_invocation::<C>(current, slot, op, timer::counter());
                finish_syscall::<C>(kernel, current)
            },
            IpcPath::Slow => slow::<C>(kernel, current, Some(op)),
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
        match k.fast_reply_recv::<C>(current, src.value(), info.value(), reply.value()) {
            Ok(ipc) => handoff(&mut k, current, &ipc),
            Err(Some(target)) => {
                TrapFrame::save_user_system(&raw mut (*current).frame);
                k.handle_reply_receive::<C>(current, &target, timer::counter());
                finish_syscall::<C>(&mut k, current)
            },
            Err(None) => slow::<C>(&mut k, current, Some(Syscall::ReplyRecvCall)),
        }
    }
}

#[moa_sec_macros::trap]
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
            ) => {
                let Some(target) = kernel.fast_receive::<C>(current, cap.value(), op) else {
                    exit::return_to_current(current)
                };
                TrapFrame::save_user_system(&raw mut (*current).frame);
                kernel.handle_receive::<C>(current, &target, op, timer::counter());
                finish_syscall::<C>(&mut kernel, current)
            },
            Some(Syscall::TrySend) => {
                let path = KernelState::fast_try_send::<C>(current, cap.value());
                finish_ipc::<C>(&mut kernel, current, &path, Syscall::TrySend)
            },
            op => slow::<C>(&mut kernel, current, op),
        }
    }
}

unsafe fn slow<C: KernelConfig>(k: &mut KernelState, current: *mut Tcb, op: Option<Syscall>) -> ! {
    unsafe {
        TrapFrame::save_user_system(&raw mut (*current).frame);
        k.handle_syscall::<C>(current, timer::counter(), op);
        finish_syscall::<C>(k, current)
    }
}

/// 短 IPC 已验证接收方地址空间，双方沿用同一调度上下文和截止点。
#[inline(always)]
unsafe fn handoff(kernel: &mut KernelState, current: *mut Tcb, ipc: &IpcHandoff) -> ! {
    // SAFETY: 快速 IPC 已完成所有权交接，目标不同于发起调用的线程且其 ASID 有效。
    unsafe {
        TrapFrame::save_user_system(&raw mut (*current).frame);
        Tcb::set_current(ipc.thread);
        exit::return_to_ipc(
            &mut kernel.context,
            ipc.thread,
            ipc.badge,
            ipc.info,
            ipc.ttbr,
            ipc.registers,
        )
    }
}
