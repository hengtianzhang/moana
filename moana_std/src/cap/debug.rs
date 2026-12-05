//! 线程硬件调试上下文的绑定及寄存器配置。

pub use moa_uapi::{
    BreakpointAccess, BreakpointId, BreakpointSize, BreakpointSpec, BreakpointState,
    BreakpointType, DebugContext,
};
use moa_uapi::{Cap, DebugContextOp, IpcBuffer, MessageInfo, Tcb};

use super::error::{Error, Result, decode_status};
use crate::ipc::{call0_0, call0_1, call1_1, call1_4, call2_1, call4_1, ipc_buffer};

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

/// 解除调试上下文与线程的绑定，恢复目标进程的软件断点。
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

/// 设置断点、观察点或单步，返回其 ID。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`debug_bind`]。使用软件断点时，调用者须协调目标代码的写入和执行。
#[inline]
pub unsafe fn debug_set_breakpoint(
    debug: Cap<DebugContext>,
    spec: &BreakpointSpec,
) -> Result<BreakpointId> {
    let label = DebugContextOp::SetBreakpoint.value();
    let debug = debug.erase();
    let (_, info, mr0) = match *spec {
        BreakpointSpec::Instruction { addr } => {
            let info = MessageInfo::new(label, 2);
            // SAFETY: 调用者保证断点操作及缓冲区绑定，参数位置遵循 UAPI。
            unsafe { call2_1(debug, info, BreakpointType::Instruction.value(), addr) }
        },
        BreakpointSpec::Data { addr, size, access } => {
            let info = MessageInfo::new(label, 4);
            // SAFETY: 调用者保证断点操作及缓冲区绑定，参数位置遵循 UAPI。
            unsafe {
                call4_1(
                    debug,
                    info,
                    BreakpointType::Data.value(),
                    addr,
                    size.value(),
                    access.value(),
                )
            }
        },
        BreakpointSpec::SingleStep { count } => {
            let info = MessageInfo::new(label, 2);
            // SAFETY: 调用者保证目标线程的调试状态，参数位置遵循 UAPI。
            unsafe { call2_1(debug, info, BreakpointType::SingleStep.value(), count) }
        },
        BreakpointSpec::Software { addr, frame } => {
            let info = MessageInfo::with_caps(label, 1, 2);
            // SAFETY: 调用者独占缓冲区，Cap0 传递目标代码 Frame。
            unsafe {
                IpcBuffer::from_ptr(ipc_buffer()).set_cap(0, frame);
                call2_1(debug, info, BreakpointType::SoftwareBreakRequest.value(), addr)
            }
        },
    };
    decode_status!(info, mr0 => {
        let id = BreakpointId::from(mr0);
        if info.nr_mrs() == 1 && !id.is_none() {
            Ok(id)
        } else {
            Err(Error::InvalidReply)
        }
    })
}

/// 按 ID 查询断点、观察点或单步的当前设置。
///
/// # Errors
///
/// 返回内核错误、短回复或字段编码错误。
///
/// # Safety
///
/// 同 [`debug_bind`]。
#[inline]
pub unsafe fn debug_get_breakpoint(
    debug: Cap<DebugContext>,
    id: BreakpointId,
) -> Result<BreakpointState> {
    let info = MessageInfo::new(DebugContextOp::GetBreakpoint.value(), 1);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) = unsafe { call1_4(debug.erase(), info, id.value()) };
    decode_status!(info, mr0 => {
        breakpoint_result(info.nr_mrs(), &[mr0, mr1, mr2, mr3], || {
            // SAFETY: 已确认成功回复的 MR4 有效，调用者保证缓冲区可读。
            unsafe { (*ipc_buffer()).mr(4) }
        })
    })
}

/// 停用并清除指定的断点、观察点或单步。
///
/// # Errors
///
/// 返回携带详情的能力错误。
///
/// # Safety
///
/// 同 [`debug_set_breakpoint`]。
#[inline]
pub unsafe fn debug_unset_breakpoint(debug: Cap<DebugContext>, id: BreakpointId) -> Result<()> {
    let info = MessageInfo::new(DebugContextOp::UnsetBreakpoint.value(), 1);
    // SAFETY: 调用者保证目标能力及操作符合 UAPI。
    let (_, info, mr0) = unsafe { call1_1(debug.erase(), info, id.value()) };
    decode_status!(info, mr0)
}

#[inline]
fn breakpoint_result(
    count: u64,
    &[kind, argument, size, access]: &[u64; 4],
    enabled: impl FnOnce() -> u64,
) -> Result<BreakpointState> {
    if count != 5 {
        return Err(Error::InvalidReply);
    }
    let kind = BreakpointType::try_from(kind).ok_or(Error::InvalidReply)?;
    let state = match kind {
        BreakpointType::Instruction => BreakpointState::Instruction { addr: argument },
        BreakpointType::Data => BreakpointState::Data {
            addr: argument,
            size: match size {
                1 => BreakpointSize::BYTES_1,
                2 => BreakpointSize::BYTES_2,
                4 => BreakpointSize::BYTES_4,
                8 => BreakpointSize::BYTES_8,
                _ => return Err(Error::InvalidReply),
            },
            access: BreakpointAccess::try_from(access).ok_or(Error::InvalidReply)?,
        },
        BreakpointType::SingleStep => BreakpointState::SingleStep { remaining: argument },
        BreakpointType::SoftwareBreakRequest => BreakpointState::Software { addr: argument },
    };
    let active = kind != BreakpointType::SingleStep || argument != 0;
    if enabled() != u64::from(active) {
        return Err(Error::InvalidReply);
    }
    Ok(state)
}

#[cfg(test)]
mod tests {
    use moa_uapi::{BreakpointAccess, BreakpointSize, BreakpointState, BreakpointType};

    use super::breakpoint_result;
    use crate::cap::Error;

    #[test]
    fn breakpoint_result_checks_length_and_decodes_by_kind() {
        let data = BreakpointType::Data.value();
        let access = BreakpointAccess::ReadWrite;
        let head = [data, 0x4000, 8, access.value()];
        assert_eq!(
            breakpoint_result(4, &head, || panic!("reply has no MR4")),
            Err(Error::InvalidReply)
        );
        assert_eq!(
            breakpoint_result(5, &head, || 1),
            Ok(BreakpointState::Data { addr: 0x4000, size: BreakpointSize::BYTES_8, access })
        );
        assert_eq!(
            breakpoint_result(5, &[data, 0x4000, 3, 0], || panic!("invalid size")),
            Err(Error::InvalidReply)
        );
        let step = BreakpointType::SingleStep.value();
        assert_eq!(
            breakpoint_result(5, &[step, 0, 0, 0], || 0),
            Ok(BreakpointState::SingleStep { remaining: 0 })
        );
        let software = BreakpointType::SoftwareBreakRequest.value();
        assert_eq!(
            breakpoint_result(5, &[software, 0x4000, 0, 0], || 1),
            Ok(BreakpointState::Software { addr: 0x4000 })
        );
    }
}
