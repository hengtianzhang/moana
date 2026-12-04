//! 线程硬件调试上下文的绑定及寄存器配置。

pub use moa_uapi::{Breakpoint, BreakpointAccess, BreakpointSize, BreakpointType, DebugContext};
use moa_uapi::{Cap, DebugContextOp, IpcBuffer, MessageInfo, Tcb};

use super::error::{Error, Result, decode_status};
use crate::ipc::{call0_0, call0_1, call1_2, call1_4, call2_1, call4_2, ipc_buffer};

/// 将调试上下文绑定到目标线程。
///
/// # Errors
/// 任一方已有绑定时返回对象操作错误。
///
/// # Safety
/// 调用线程的 IPC buffer 须有效、已初始化且独占，调用前须结束对它的 Rust 借用。
#[inline]
pub unsafe fn debug_bind(debug: Cap<DebugContext>, tcb: Cap<Tcb>) -> Result<()> {
    // SAFETY: 调用者独占 IPC buffer，Cap0 携带目标 TCB。
    unsafe { IpcBuffer::from_ptr(ipc_buffer()).set_cap(0, tcb) };
    let info = MessageInfo::with_caps(DebugContextOp::Bind.value(), 1, 0);
    // SAFETY: 调用者保证目标线程和调试上下文的绑定有效。
    let (_, info, mr0) = unsafe { call0_1(debug.erase(), info) };
    decode_status!(info, mr0)
}

/// 解除调试上下文与线程的绑定，保留断点配置。
///
/// # Errors
/// 上下文未绑定时返回对象操作错误。
///
/// # Safety
/// 调用者须维护目标线程的调试状态。
#[inline]
pub unsafe fn debug_unbind(debug: Cap<DebugContext>) -> Result<()> {
    let info = MessageInfo::new(DebugContextOp::Unbind.value(), 0);
    // SAFETY: 调用者负责目标线程的调试状态。
    let (_, info) = unsafe { call0_0(debug.erase(), info) };
    decode_status!(info)
}

/// 设置硬件指令断点或数据观察点。
///
/// 请求参数、权限及行为见 [`DebugContextOp::SetBreakpoint`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`debug_bind`]，调用不得破坏存活的内存与线程上下文。
#[inline]
pub unsafe fn debug_set_breakpoint(
    debug: Cap<DebugContext>,
    bp: u64,
    vaddr: u64,
    kind: BreakpointType,
    size: BreakpointSize,
    access: BreakpointAccess,
) -> Result<()> {
    let ptr = ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ptr);
        buffer.set_mr(4, access.value());
    }
    let info = MessageInfo::new(DebugContextOp::SetBreakpoint.value(), 5);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1) =
        unsafe { call4_2(debug.erase(), info, bp, vaddr, kind.value(), size.value()) };
    decode_status!(info, mr0, mr1)
}

/// 调用 [`DebugContextOp::GetBreakpoint`]，验证枚举字段后构造结果。
///
/// # Errors
///
/// 返回内核错误、短回复或字段编码错误。
///
/// # Safety
///
/// 同 [`debug_bind`]。
#[inline]
pub unsafe fn debug_get_breakpoint(debug: Cap<DebugContext>, bp: u64) -> Result<Breakpoint> {
    let info = MessageInfo::new(DebugContextOp::GetBreakpoint.value(), 1);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { call1_4(debug.erase(), info, bp) };
    decode_status!(info, mr0, mr1 => {
        breakpoint_result(info.nr_mrs(), &[mr0, mr1, mr2, mr3], || {
            // SAFETY: 已确认成功回复的 MR4 有效，调用者保证缓冲区可读。
            unsafe { (*ipc_buffer()).mr(4) != 0 }
        })
    })
}

/// 停用并清除一个硬件断点。
///
/// 请求参数、权限及行为见 [`DebugContextOp::UnsetBreakpoint`]。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// `debug` 须指向有效的调试上下文能力，调用者须维护线程的调试状态。
#[inline]
pub unsafe fn debug_unset_breakpoint(debug: Cap<DebugContext>, bp: u64) -> Result<()> {
    let info = MessageInfo::new(DebugContextOp::UnsetBreakpoint.value(), 1);
    // SAFETY: 调用者保证目标能力及操作符合 UAPI。
    let (_, info, mr0, mr1) = unsafe { call1_2(debug.erase(), info, bp) };
    decode_status!(info, mr0, mr1)
}

/// 调用 [`DebugContextOp::ConfigureSingleStep`]，返回是否消耗断点槽。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// `debug` 须指向有效的调试上下文能力，调用者须维护线程的调试状态。
#[inline]
pub unsafe fn debug_configure_single_step(
    debug: Cap<DebugContext>,
    bp: u64,
    n_insns: u64,
) -> Result<bool> {
    let info = MessageInfo::new(DebugContextOp::ConfigureSingleStep.value(), 2);
    // SAFETY: 调用者保证目标能力及操作符合 UAPI。
    let (_, info, mr0) = unsafe { call2_1(debug.erase(), info, bp, n_insns) };
    decode_status!(info => Ok(mr0 != 0))
}

/// 校验断点种类、范围大小和访问类型的编码。
#[inline]
fn breakpoint_result(
    count: u64,
    [vaddr, kind, size, access]: &[u64; 4],
    enabled: impl FnOnce() -> bool,
) -> Result<Breakpoint> {
    if count < 5 {
        return Err(Error::InvalidReply);
    }
    Ok(Breakpoint {
        vaddr: *vaddr,
        kind: BreakpointType::try_from(*kind).ok_or(Error::InvalidReply)?,
        size: match size {
            0 => BreakpointSize::INSN,
            1 => BreakpointSize::BYTES_1,
            2 => BreakpointSize::BYTES_2,
            4 => BreakpointSize::BYTES_4,
            8 => BreakpointSize::BYTES_8,
            _ => return Err(Error::InvalidReply),
        },
        access: BreakpointAccess::try_from(*access).ok_or(Error::InvalidReply)?,
        enabled: enabled(),
    })
}

#[cfg(test)]
mod tests {
    use core::mem::MaybeUninit;

    use moa_uapi::{Breakpoint, BreakpointAccess, BreakpointSize, BreakpointType, IpcBuffer};

    use super::breakpoint_result;
    use crate::cap::Error;

    #[test]
    fn breakpoint_result_requires_the_fifth_word_and_valid_fields() {
        let mut storage = MaybeUninit::<IpcBuffer>::uninit();
        // SAFETY: 局部存储具有正确容量和对齐，且独占访问。
        let buffer = unsafe { IpcBuffer::init(storage.as_mut_ptr()) };
        buffer.msg[..4].fill(u64::MAX);
        buffer.msg[4] = 1;
        let head = [0x4000, BreakpointType::Data.value(), 8, BreakpointAccess::ReadWrite.value()];
        assert_eq!(
            breakpoint_result(4, &head, || panic!("reply has no MR4")),
            Err(Error::InvalidReply)
        );
        assert_eq!(
            breakpoint_result(5, &head, || buffer.mr(4) != 0),
            Ok(Breakpoint {
                vaddr: 0x4000,
                kind: BreakpointType::Data,
                size: BreakpointSize::BYTES_8,
                access: BreakpointAccess::ReadWrite,
                enabled: true,
            })
        );
        assert_eq!(
            breakpoint_result(5, &[0x4000, u64::MAX, 8, 0], || panic!("invalid kind")),
            Err(Error::InvalidReply)
        );
        assert_eq!(
            breakpoint_result(5, &[0x4000, 0, 8, u64::MAX], || panic!("invalid access")),
            Err(Error::InvalidReply)
        );
        assert_eq!(
            breakpoint_result(5, &[0x4000, 0, 3, 0], || panic!("invalid size")),
            Err(Error::InvalidReply)
        );
        buffer.msg[4] = 0;
        assert!(!breakpoint_result(5, &head, || buffer.mr(4) != 0).unwrap().enabled);
        let cleared = [0, BreakpointType::Data.value(), 0, BreakpointAccess::Read.value()];
        assert_eq!(breakpoint_result(5, &cleared, || false).unwrap().size, BreakpointSize::INSN);
        assert!(buffer.msg[..4].iter().all(|&word| word == u64::MAX));
    }
}
