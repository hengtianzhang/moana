//! 固定八个消息字的固件调用。
//! 固件执行时间取决于平台和具体功能，实时路径须采用已完成时延分析的功能。

pub use moa_uapi::Firmware;
use moa_uapi::{Cap, FirmwareOp, IpcBuffer, MessageInfo};

use super::error::{Error, Result, decode_status};
use crate::ipc::{call4_4, ipc_buffer};

/// 调用 [`FirmwareOp::Call`]，成功时将回复写回 `args`。
///
/// 请求和回复都按 `x0` 到 `x7` 的顺序排列。未使用的请求字按固件功能约定填写。
/// 调用者按具体固件功能解释返回值，包括固件自身的错误码。
///
/// # Errors
///
/// 内核拒绝调用时返回对应错误。成功回复的字数不为八时返回 `InvalidReply`。
/// 失败时保留 `args` 的内容。
///
/// # Safety
///
/// 调用期间，若 `firmware` 解析到非空槽，该槽须持有 `Firmware` 能力。
/// 当前线程须绑定有效、已初始化、可读写的 IPC buffer，并在 TLS 中设置对应指针。
/// 缓冲区须供本次调用独占使用。`args` 不得与其物理内存重叠。
/// 调用者还须满足固件功能自身的内存及设备访问要求。
/// 能力操作不得破坏存活的 Rust 内存、引用和线程执行上下文。
#[inline]
pub unsafe fn firmware_call(
    firmware: Cap<Firmware>,
    args: &mut [u64; FirmwareOp::WORDS],
) -> Result<()> {
    let words = FirmwareOp::WORDS as u64;
    let buffer_ptr = ipc_buffer();
    // SAFETY: 缓冲区有效且独占，借用在系统调用前结束。
    let buffer = unsafe { IpcBuffer::from_ptr(buffer_ptr) };
    buffer.msg[4..FirmwareOp::WORDS].copy_from_slice(&args[4..]);
    let info = MessageInfo::new(FirmwareOp::Call.value(), 0, 0, words);
    // SAFETY: 请求的前四个字由寄存器传递，后四个字已写入缓冲区。
    let (_, info, x0, x1, x2, x3) =
        unsafe { call4_4(firmware.erase(), info, args[0], args[1], args[2], args[3]) };
    decode_status!(info, x0 => {
        if info.nr_mrs() != words {
            return Err(Error::InvalidReply);
        }
        // SAFETY: 回复已完成，缓冲区有效且与 args 不重叠。
        let buffer = unsafe { &*buffer_ptr };
        args[..4].copy_from_slice(&[x0, x1, x2, x3]);
        args[4..].copy_from_slice(&buffer.msg[4..FirmwareOp::WORDS]);
        Ok(())
    })
}
