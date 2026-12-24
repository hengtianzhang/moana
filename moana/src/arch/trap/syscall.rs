// SPDX-License-Identifier: Apache-2.0
//! SVC entry, IPC fast handoff, and system call fallback.

use moa_uapi::{AnyObject, Cap, MessageInfo, Reply, Syscall, Waitable};

use super::dispatch::finish_syscall;
use super::exit;
use crate::arch::timer;
use crate::config::KernelConfig;
use crate::kernel::{KERNEL, KernelState};
use crate::object::Tcb;
use crate::syscall::{IpcHandoff, IpcPath};

#[moa_sec_macros::trap]
pub(super) extern "C" fn handle_call<C: KernelConfig>(cap: Cap<AnyObject>, info: MessageInfo) -> ! {
    // SAFETY: SVC entry has saved user context. The current core holds exclusive kernel state.
    unsafe {
        let mut kernel = KERNEL.fake_lock();
        let current = Tcb::current();
        let path = kernel.fast_call::<C>(current, cap.value(), info.value());
        finish_ipc::<C>(&mut kernel, current, &path, Syscall::Call)
    }
}

#[moa_sec_macros::trap]
pub(super) extern "C" fn handle_send<C: KernelConfig>(cap: Cap<AnyObject>) -> ! {
    // SAFETY: SVC entry has saved user context. The current core holds exclusive kernel state.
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
    // SAFETY: The entry holds exclusive state for this core. The capability slot and context
    // handoff are validated by the corresponding fast path.
    unsafe {
        match *path {
            IpcPath::Handoff(ref ipc) => handoff::<C>(kernel, ipc),
            IpcPath::Resume => exit::return_to_current(current),
            IpcPath::Invoke(slot) => {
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
            Ok(ipc) => handoff::<C>(&mut k, &ipc),
            Err(Some(target)) => {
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
    // SAFETY: Only the user SVC entry will be dispatched here, and both context and object are
    // exclusively owned by this core.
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
        k.handle_syscall::<C>(current, timer::counter(), op);
        finish_syscall::<C>(k, current)
    }
}

/// Switch the delivered IPC to the receiver, retaining the inherited
/// scheduling context and deadline.
#[inline(always)]
unsafe fn handoff<C: KernelConfig>(kernel: &mut KernelState, ipc: &IpcHandoff) -> ! {
    // SAFETY: Fast IPC has transferred ownership. The destination differs from the calling thread
    // and has a valid ASID.
    unsafe {
        Tcb::set_current(ipc.thread);
        exit::return_to_ipc::<C>(kernel, ipc.thread, ipc.badge, ipc.info, ipc.ttbr, ipc.registers)
    }
}
