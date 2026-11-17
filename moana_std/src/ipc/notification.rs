//! 不依赖 IPC buffer 的通知及 SGI 操作。

use moa_uapi::{Badge, Cap};
pub use moa_uapi::{Notification, SgiSignal};

use crate::sys;

/// 发送通知，不访问 IPC buffer。
///
/// # Safety
///
/// dest 必须确实指向通知能力；调用者须维护能力操作涉及的运行时不变量。
#[inline(always)]
pub unsafe fn signal(dest: Cap<Notification>) {
    // SAFETY: 调用者保证目标能力类型和运行时不变量，通知不传递消息字。
    unsafe { sys::signal(dest) };
}

/// 发送 SGI，不访问 IPC buffer。
///
/// # Safety
///
/// dest 必须确实指向 SGI 能力；调用者须维护设备协议及运行时不变量。
#[inline(always)]
pub unsafe fn sgi_signal(dest: Cap<SgiSignal>) {
    // SAFETY: 调用者保证目标能力类型和设备协议。
    unsafe { sys::sgi_signal(dest) };
}

/// 等待通知并返回累积的 badge，不访问 IPC buffer。
///
/// # Safety
///
/// src 必须确实指向通知能力；调用者须维护能力操作涉及的运行时不变量。
#[inline(always)]
pub unsafe fn wait(src: Cap<Notification>) -> Badge {
    // SAFETY: 调用者保证源能力为通知，只有 badge 返回值有效。
    unsafe { sys::wait(src) }
}

/// 尝试收取通知；零值的含义由应用的 badge 约定决定，不访问 IPC buffer。
///
/// # Safety
///
/// 同 [`wait`]。
#[inline(always)]
pub unsafe fn try_wait(src: Cap<Notification>) -> Badge {
    // SAFETY: 调用者保证源能力为通知，只有 badge 返回值有效。
    unsafe { sys::try_wait(src) }
}
