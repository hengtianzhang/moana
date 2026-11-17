//! 通知及 SGI 的专用调用桩，复用发送、接收编号并只使用必要寄存器。

use moa_uapi::{Badge, Cap, Notification, SgiSignal, Syscall};

use super::arch;

/// 发送通知；目标必须确实是通知能力。
#[inline(always)]
pub(crate) unsafe fn signal(dest: Cap<Notification>) {
    // SAFETY: 调用者保证实际目标为通知，内核仅读取 x0。
    unsafe { arch::syscall1(Syscall::Send.value(), dest.value()) };
}

/// 发送 SGI；目标必须确实是 SGI 能力。
#[inline(always)]
pub(crate) unsafe fn sgi_signal(dest: Cap<SgiSignal>) {
    // SAFETY: 调用者保证实际目标为 SGI，内核仅读取 x0。
    unsafe { arch::syscall1(Syscall::Send.value(), dest.value()) };
}

/// 等待通知，仅返回 badge；目标必须确实是通知能力。
#[inline(always)]
pub(crate) unsafe fn wait(src: Cap<Notification>) -> Badge {
    // SAFETY: 调用者保证实际目标为通知，内核只改写 x0。
    Badge::from(unsafe { arch::syscall1_1out(Syscall::Recv.value(), src.value()) })
}

/// 尝试收取通知，仅返回 badge；目标必须确实是通知能力。
#[inline(always)]
pub(crate) unsafe fn try_wait(src: Cap<Notification>) -> Badge {
    // SAFETY: 调用者保证实际目标为通知，内核只改写 x0。
    Badge::from(unsafe { arch::syscall1_1out(Syscall::TryRecv.value(), src.value()) })
}
