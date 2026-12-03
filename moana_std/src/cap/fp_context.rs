//! 线程 FP/SIMD 上下文的绑定与解绑。

pub use moa_uapi::FpContext;
use moa_uapi::{Cap, FpContextOp, IpcBuffer, MessageInfo, Tcb};

use super::error::{Result, decode_status};
use crate::ipc::{call0_0, call0_1, ipc_buffer};

/// 将 FP/SIMD 上下文绑定到线程。
///
/// # Errors
/// 任一方已有绑定时返回对象操作错误。
///
/// # Safety
/// 调用线程须独占有效的 IPC buffer，且调用前已结束对它的 Rust 借用。
/// 调用者须保证目标线程可以访问该上下文保存的寄存器内容。
#[inline]
pub unsafe fn fp_context_bind(fp: Cap<FpContext>, tcb: Cap<Tcb>) -> Result<()> {
    // SAFETY: 调用者独占 IPC buffer，Cap0 携带目标 TCB。
    unsafe { IpcBuffer::from_ptr(ipc_buffer()).set_cap(0, tcb) };
    let info = MessageInfo::new(FpContextOp::Bind.value(), 0, 1, 0);
    // SAFETY: 调用者保证目标线程可以接收此寄存器现场。
    let (_, info, mr0) = unsafe { call0_1(fp.erase(), info) };
    decode_status!(info, mr0)
}

/// 解绑并保存 FP/SIMD 上下文，供下次绑定使用。
///
/// # Errors
/// 上下文未绑定时返回对象操作错误。
///
/// # Safety
/// 调用者须协调目标线程对 FP/SIMD 的使用。恢复执行依赖原寄存器的代码前，
/// 须重新绑定原上下文。
#[inline]
pub unsafe fn fp_context_unbind(fp: Cap<FpContext>) -> Result<()> {
    let info = MessageInfo::new(FpContextOp::Unbind.value(), 0, 0, 0);
    // SAFETY: 调用者负责目标线程的寄存器现场。
    let (_, info) = unsafe { call0_0(fp.erase(), info) };
    decode_status!(info)
}
