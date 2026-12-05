//! 线程 FP/SIMD 上下文的绑定和寄存器读写。

use moa_uapi::{Cap, FpContextOp, IpcBuffer, MessageInfo, Tcb};
pub use moa_uapi::{FpContext, UserFpContext};

use super::error::{Error, Result, decode_status};
use crate::ipc::{call0_0, call0_1, call2_4, call3_1, call4_1, ipc_buffer};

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

/// 读取指定范围，返回实际字数，结果依次写入 IPC buffer 的 MR0 起。
///
/// 字下标见 [`UserFpContext`]，请求格式见 [`FpContextOp::ReadRegisters`]。
///
/// # Errors
/// 内核报告错误或回复超过请求数量时返回错误。
/// # Safety
/// 当前线程须独占已初始化的 IPC buffer。接收超过四个字时，
/// 缓冲区还须具备内核写权限。
#[inline]
pub unsafe fn fp_context_read_registers(fp: Cap<FpContext>, start: u64, count: u64) -> Result<u64> {
    let info = MessageInfo::new(FpContextOp::ReadRegisters.value(), 2);
    // SAFETY: 调用者独占 IPC buffer，在系统调用完成后才借用它。
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { call2_4(fp.erase(), info, start, count) };
    decode_status!(info, mr0, mr1 => {
        let read = info.nr_mrs();
        if read > count || read > UserFpContext::WORDS {
            return Err(Error::InvalidReply);
        }
        let head = read.min(4) as usize;
        // SAFETY: 调用者保证缓冲区已初始化且独占。
        let buffer = unsafe { IpcBuffer::from_ptr(ipc_buffer()) };
        buffer.msg[..head].copy_from_slice(&[mr0, mr1, mr2, mr3][..head]);
        Ok(read)
    })
}

/// 将 IPC buffer 从 MR2 起的 `count` 个字写入指定范围。
///
/// 字下标见 [`UserFpContext`]，请求格式见 [`FpContextOp::WriteRegisters`]。
///
/// # Errors
/// 数量为零、超过 [`UserFpContext::WORDS`] 或内核拒绝请求时返回错误。
/// # Safety
/// 调用者须保证写入的寄存器值适合目标线程恢复执行。
/// 当前线程须独占已初始化的 IPC buffer。写入超过两个字时，
/// 缓冲区还须具备内核读权限。
#[inline]
pub unsafe fn fp_context_write_registers(fp: Cap<FpContext>, start: u64, count: u64) -> Result<()> {
    if count == 0 || count > UserFpContext::WORDS {
        return Err(Error::InvalidArgument { index: 1 });
    }
    let info = MessageInfo::new(FpContextOp::WriteRegisters.value(), 2 + count);
    // SAFETY: 调用者保证输入有效，缓冲区的借用在系统调用前结束。
    let (_, info, mr0) = unsafe {
        let buffer = IpcBuffer::from_ptr(ipc_buffer());
        let first = buffer.mr(2);
        if count == 1 {
            call3_1(fp.erase(), info, start, count, first)
        } else {
            let second = buffer.mr(3);
            call4_1(fp.erase(), info, start, count, first, second)
        }
    };
    decode_status!(info, mr0)
}
