//! 固件调用及寄存器返回值，直接按 UAPI 编码并调用 `sys`。
//! 固件执行时间取决于平台和具体功能，实时路径须采用已完成时延分析的功能。

pub use moa_uapi::Firmware;
use moa_uapi::{Cap, FirmwareOp, IpcBuffer, MessageInfo};

use super::error::{Error, Result, decode_error};
use crate::ipc::ipc_buffer;
use crate::sys;

/// 调用 [`FirmwareOp::Call`]，返回固件的八个寄存器。
///
/// MR0–MR3 直接走寄存器，MR4–MR7 通过 IPC buffer 传递。
/// 固件自身的错误码保留在八个返回值中，不转成能力错误。
///
/// # Errors
///
/// 内核错误直接携带详情；回复不足八个字时返回 `InvalidReply`。
///
/// # Safety
///
/// 调用线程的 TLS 和 IPC buffer 必须就绪，用户指针与内核绑定须指向同一块缓冲区。
/// 调用期间缓冲区须有效、可读写且独占，不得存在冲突的引用或映射别名访问。
/// 调用者还须满足固件功能自身的内存及设备访问要求。
/// 能力操作不得破坏存活的 Rust 内存、引用和线程执行上下文。
#[inline]
pub unsafe fn firmware_call(firmware: Cap<Firmware>, args: [u64; 8]) -> Result<[u64; 8]> {
    let ptr = ipc_buffer();
    // SAFETY: 调用者保证缓冲区有效且独占，借用在系统调用前结束。
    unsafe {
        let buffer = IpcBuffer::from_ptr(ptr);
        buffer.msg[4..8].copy_from_slice(&args[4..]);
    }
    let info = MessageInfo::new(FirmwareOp::Call.value(), 0, 0, 8);
    // SAFETY: 调用者保证能力操作及缓冲区绑定，参数位置遵循 UAPI。
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { sys::call(firmware.erase(), info, args[0], args[1], args[2], args[3]) };
    if info.label() == 0 {
        // SAFETY: 调用返回后缓冲区仍有效且独占，MR4–MR7 保存其余结果。
        let buffer = unsafe { &*ptr };
        call_result(info.nr_mrs(), [mr0, mr1, mr2, mr3], buffer)
    } else {
        // SAFETY: 查找错误可能读取 MR4，调用返回后缓冲区仍有效且独占。
        unsafe { decode_error(ptr, info, mr0, mr1, mr2, mr3) }
    }
}

/// 固件结果需要完整八个字，前四个直接取自返回寄存器。
#[inline]
const fn call_result(
    count: u64,
    [r0, r1, r2, r3]: [u64; 4],
    buffer: &IpcBuffer,
) -> Result<[u64; 8]> {
    if count < 8 {
        return Err(Error::InvalidReply);
    }
    Ok([r0, r1, r2, r3, buffer.msg[4], buffer.msg[5], buffer.msg[6], buffer.msg[7]])
}

#[cfg(test)]
mod tests {
    use core::mem::MaybeUninit;

    use moa_uapi::IpcBuffer;

    use super::call_result;
    use crate::cap::Error;

    #[test]
    fn firmware_result_uses_register_head_and_requires_memory_tail() {
        let mut storage = MaybeUninit::<IpcBuffer>::uninit();
        // SAFETY: 局部存储具有正确容量和对齐，且独占访问。
        let buffer = unsafe { IpcBuffer::init(storage.as_mut_ptr()) };
        buffer.msg[..8].copy_from_slice(&[91, 92, 93, 94, 5, 6, 7, 8]);
        for count in [0, 4, 7] {
            assert_eq!(call_result(count, [1, 2, 3, 4], buffer), Err(Error::InvalidReply));
        }
        assert_eq!(call_result(8, [1, 2, 3, 4], buffer), Ok([1, 2, 3, 4, 5, 6, 7, 8]));
        assert_eq!(buffer.msg[..4], [91, 92, 93, 94]);
    }
}
