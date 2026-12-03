//! 核间中断发送。

pub use moa_uapi::IpiSignal;
use moa_uapi::{Cap, Syscall};

use crate::sys::syscall;

/// 发送核间中断，不访问 IPC buffer。
///
/// # Safety
///
/// `dest` 须指向 IPI 发送能力，目标核下线前，应用须协调各发送方停止投递。
#[inline(always)]
pub unsafe fn ipi_signal(dest: Cap<IpiSignal>) {
    // 目标为 IPI 发送能力时，内核仅读取 x0。
    syscall!(Syscall::Send.value(), ["x0" => dest.value()], [], [] => ());
}
