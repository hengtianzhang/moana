//! 固件调用及寄存器返回值，直接按 UAPI 编码并调用 `sys`。
//! 固件执行时间取决于平台和具体功能，实时路径须采用已完成时延分析的功能。

use core::ptr;

pub use moa_uapi::Firmware;
use moa_uapi::{Cap, FirmwareOp, IpcBuffer, MessageInfo};

use super::error::{Error, Result, decode_status};
use crate::ipc::{call4_4, ipc_buffer};

const REGISTER_MRS: usize = 4;

/// 调用 [`FirmwareOp::Call`]，将结果原地写回 `args`。
///
/// 按 `args` 的长度发送消息。消息字的含义由应用与固件约定。
/// 成功时写回与切片等长的回复前缀。
///
/// # Errors
///
/// 切片超过 [`MessageInfo::MAX_MRS`] 个字时返回 `RegisterCount`。
/// 内核错误直接携带详情。成功回复短于切片或超出消息上限时返回 `InvalidReply`。
/// 返回错误时保留 `args` 的原值。
///
/// # Safety
///
/// 以下要求适用于长度未超过 [`MessageInfo::MAX_MRS`] 的切片。
/// 调用期间，若 `firmware` 解析到非空槽，该槽须持有 `Firmware` 能力。
/// 切片超过四个字时，调用线程的 TLS 和 IPC buffer 须就绪，
/// 且 TLS 中的缓冲区指针须与内核绑定一致。
/// 内核使用的缓冲区须有效且独占，`args` 不得与该缓冲区的物理内存重叠。
/// 调用者还须满足固件功能自身的内存及设备访问要求。
/// 能力操作不得破坏存活的 Rust 内存、引用和线程执行上下文。
#[inline]
pub unsafe fn firmware_call(firmware: Cap<Firmware>, args: &mut [u64]) -> Result<()> {
    let len = args.len();
    if len as u64 > MessageInfo::MAX_MRS {
        return Err(Error::RegisterCount);
    }
    let buffer = if len > REGISTER_MRS {
        let ptr = ipc_buffer();
        // SAFETY: 长消息的缓冲区有效且独占，借用在系统调用前结束。
        write_request_tail(args, unsafe { IpcBuffer::from_ptr(ptr) });
        ptr
    } else {
        ptr::null_mut()
    };
    let info = MessageInfo::new(FirmwareOp::Call.value(), 0, 0, len as u64);
    let word = |index| args.get(index).copied().unwrap_or(0);
    // SAFETY: MR 数量与切片长度一致，长消息的尾部已写入缓冲区。
    let (_, info, mr0, mr1, mr2, mr3) =
        unsafe { call4_4(firmware.erase(), info, word(0), word(1), word(2), word(3)) };
    decode_status!(info, mr0 => {
        call_result(info.nr_mrs(), args, mr0, mr1, mr2, mr3, || {
            // SAFETY: 仅长回复读取缓冲区，此时指针非空且有效，与 args 不重叠。
            unsafe { &*buffer }
        })
    })
}

#[inline]
fn write_request_tail(args: &[u64], buffer: &mut IpcBuffer) {
    buffer.msg[REGISTER_MRS..args.len()].copy_from_slice(&args[REGISTER_MRS..]);
}

#[inline]
fn call_result<'a>(
    count: u64,
    args: &mut [u64],
    mr0: u64,
    mr1: u64,
    mr2: u64,
    mr3: u64,
    read_buffer: impl FnOnce() -> &'a IpcBuffer,
) -> Result<()> {
    let len = args.len();
    if !(len as u64..=MessageInfo::MAX_MRS).contains(&count) {
        return Err(Error::InvalidReply);
    }
    for (word, mr) in args.iter_mut().zip([mr0, mr1, mr2, mr3]) {
        *word = mr;
    }
    if len > REGISTER_MRS {
        args[REGISTER_MRS..].copy_from_slice(&read_buffer().msg[REGISTER_MRS..len]);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use core::mem::MaybeUninit;

    use moa_uapi::{IpcBuffer, MessageInfo};

    use super::{REGISTER_MRS, call_result, write_request_tail};
    use crate::cap::Error;

    #[test]
    fn firmware_request_writes_only_the_message_tail() {
        let mut storage = MaybeUninit::<IpcBuffer>::uninit();
        // SAFETY: 局部存储具有正确容量和对齐，且独占访问。
        let buffer = unsafe { IpcBuffer::init(storage.as_mut_ptr()) };
        let input = buffer.msg.map(|_| 1);
        assert_eq!(input.len() as u64, MessageInfo::MAX_MRS);
        for len in REGISTER_MRS + 1..=input.len() {
            buffer.msg.fill(99);
            write_request_tail(&input[..len], buffer);
            assert_eq!(buffer.msg[..REGISTER_MRS], [99; REGISTER_MRS]);
            assert_eq!(buffer.msg[REGISTER_MRS..len], input[REGISTER_MRS..len]);
            assert!(buffer.msg[len..].iter().all(|&word| word == 99));
        }
    }

    #[test]
    fn firmware_result_updates_only_the_requested_words() {
        let mut storage = MaybeUninit::<IpcBuffer>::uninit();
        // SAFETY: 局部存储具有正确容量和对齐，且独占访问。
        let buffer = unsafe { IpcBuffer::init(storage.as_mut_ptr()) };
        let mut expected = buffer.msg.map(|_| 5);
        expected[..REGISTER_MRS].copy_from_slice(&[1, 2, 3, 4]);
        buffer.msg[REGISTER_MRS..].copy_from_slice(&expected[REGISTER_MRS..]);
        assert_eq!(call_result(0, &mut [], 1, 2, 3, 4, || panic!("empty reply")), Ok(()));
        for len in 1..=expected.len() {
            let mut output = expected.map(|_| 99);
            for count in [(len - 1) as u64, MessageInfo::MAX_MRS + 1] {
                assert_eq!(
                    call_result(count, &mut output[..len], 1, 2, 3, 4, || {
                        panic!("invalid reply must not read the buffer")
                    }),
                    Err(Error::InvalidReply)
                );
                assert!(output.iter().all(|&word| word == 99));
            }
            assert_eq!(
                call_result(len as u64, &mut output[..len], 1, 2, 3, 4, || {
                    assert!(len > REGISTER_MRS);
                    buffer
                }),
                Ok(())
            );
            assert_eq!(output[..len], expected[..len]);
            assert!(output[len..].iter().all(|&word| word == 99));
        }
    }
}
