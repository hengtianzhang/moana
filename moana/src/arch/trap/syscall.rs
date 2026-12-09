// SPDX-License-Identifier: Apache-2.0
//! SVC 入口、IPC 快速交接和系统调用回退。

use moa_uapi::{AnyObject, Cap, MessageInfo, Reply, Syscall, Waitable};

use super::dispatch::finish_syscall;
use super::exit;
use crate::arch::{mmu, regs};
use crate::config::KernelConfig;
use crate::kernel::{KERNEL, KernelState};
use crate::object::{Tcb, TcbSlot, VSpaceCap};
use crate::syscall::{IpcPath, ReceivePath};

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
            IpcPath::Resume => exit::return_to_current(current),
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
                ReceivePath::Resume => exit::return_to_current(current),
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
        exit::return_to_ipc(next, badge, info, install, registers)
    }
}
