//! 线程 FP/SIMD 上下文的绑定和寄存器读写。

use moa_uapi::{Cap, FpContextOp, IpcBuffer, MessageInfo, Tcb};
pub use moa_uapi::{FpContext, UserFpContext};

use super::error::{Result, decode_status};
use crate::ipc::{self, call0_0, call0_1};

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
    unsafe { IpcBuffer::from_ptr(ipc::ipc_buffer()).set_cap(0, tcb) };
    let info = MessageInfo::with_caps(FpContextOp::Bind.value(), 1, 0);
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
    let info = MessageInfo::new(FpContextOp::Unbind.value(), 0);
    // SAFETY: 调用者负责目标线程的寄存器现场。
    let (_, info) = unsafe { call0_0(fp.erase(), info) };
    decode_status!(info)
}

/// 将目标现场的指定范围读到 IPC buffer 的 `msg[start..start + count]`，成功返回 `count`。
///
/// 字下标见 [`UserFpContext`]，请求格式见 [`FpContextOp::ReadRegisters`]。
///
/// # Errors
/// 范围无效或缺少可写 IPC buffer 时返回错误。
/// # Safety
/// 当前线程须独占已初始化且内核可写的 IPC buffer，调用前须结束对它的借用。
#[inline]
pub unsafe fn fp_context_read_registers(fp: Cap<FpContext>, start: u64, count: u64) -> Result<u64> {
    let info = MessageInfo::new(FpContextOp::ReadRegisters.value(), 2);
    // SAFETY: 调用者保证目标能力有效，内核可写入调用线程的缓冲区。
    let (_, info, mr0) = unsafe { ipc::call2_1(fp.erase(), info, start, count) };
    decode_status!(info, mr0 => Ok(count))
}

/// 将 IPC buffer 的 `msg[start..start + count]` 写入目标现场的相同范围。
///
/// 字下标见 [`UserFpContext`]，请求格式见 [`FpContextOp::WriteRegisters`]。
///
/// # Errors
/// 范围无效或缺少可读 IPC buffer 时返回错误。
/// # Safety
/// 调用者须保证写入的寄存器值适合目标线程恢复执行。
/// 当前线程须独占已初始化且内核可读的 IPC buffer，调用前须结束对它的借用。
#[inline]
pub unsafe fn fp_context_write_registers(fp: Cap<FpContext>, start: u64, count: u64) -> Result<()> {
    let info = MessageInfo::new(FpContextOp::WriteRegisters.value(), 2);
    // SAFETY: 调用者保证输入数据有效，内核可读取调用线程的缓冲区。
    let (_, info, mr0) = unsafe { ipc::call2_1(fp.erase(), info, start, count) };
    decode_status!(info, mr0)
}
