//! 不依赖 IPC buffer 的通知收发操作。

pub use moa_uapi::Notification;
use moa_uapi::{Badge, Cap, Syscall};

use crate::sys::syscall;

/// 发送通知，不访问 IPC buffer。
///
/// # Safety
///
/// dest 必须确实指向通知能力；调用者须维护能力操作涉及的运行时不变量。
#[inline(always)]
pub unsafe fn signal(dest: Cap<Notification>) {
    // 目标为通知能力时，内核仅读取 x0。
    syscall!(Syscall::Send.value(), ["x0" => dest.value()], [], [] => ());
}

/// 等待通知并返回累积的 badge，不访问 IPC buffer。
///
/// # Safety
///
/// src 必须确实指向通知能力；调用者须维护能力操作涉及的运行时不变量。
#[inline(always)]
pub unsafe fn wait(src: Cap<Notification>) -> Badge {
    // 接收通知时，内核只写回 x0。
    syscall!(Syscall::Recv.value(), ["x0" => src.value()], ["x0" => badge], [] => Badge::from(badge))
}

/// 尝试收取通知；零值的含义由应用的 badge 约定决定，不访问 IPC buffer。
///
/// # Safety
///
/// 同 [`wait`]。
#[inline(always)]
pub unsafe fn try_wait(src: Cap<Notification>) -> Badge {
    // 接收通知时，内核只写回 x0。
    syscall!(
        Syscall::TryRecv.value(),
        ["x0" => src.value()],
        ["x0" => badge],
        [] => Badge::from(badge)
    )
}
