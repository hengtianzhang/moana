//! 当前线程的调度操作。

use moa_uapi::Syscall;

use crate::sys::syscall;

/// 放弃当前补充片的剩余预算。
///
/// 等待后续预算补充后才能继续运行，行为见 [`moa_uapi::Syscall::YieldBudget`]。
/// 无需 TLS 或 IPC buffer，没有参数和返回值。
#[inline(always)]
pub fn yield_budget() {
    syscall!(Syscall::YieldBudget.value(), [], [], [] => ());
}
