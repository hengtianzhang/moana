//! 接收内核发送到故障端点的消息。

use moa_uapi::{Badge, Cap, Endpoint, Fault, FaultDecodeError, Reply};

use super::{IpcBuffer, ipc_buffer, recv_call4};

/// 等待故障，返回发送端点的 badge 及故障详情，并在 `reply` 中保存回复关系。
///
/// # Errors
///
/// 消息截断或不符合故障 ABI 时返回解码错误。接收已发生，回复关系仍由调用方管理。
///
/// # Safety
///
/// `endpoint` 须为接收故障的端点，`reply` 须可用于保存本次回复关系。
/// IPC buffer 的映射和借用须满足 [`recv_call4`] 的要求。
pub unsafe fn recv_fault(
    endpoint: Cap<Endpoint>,
    reply: Cap<Reply>,
) -> Result<(Badge, Fault), FaultDecodeError> {
    // SAFETY: 调用方保证端点、回复对象和 IPC buffer 满足接收要求。
    let (badge, info, mr0, mr1, mr2, mr3) = unsafe { recv_call4(endpoint.into(), reply) };
    let pointer = ipc_buffer();
    let available = if pointer.is_null() { 4 } else { Fault::MAX_MRS };
    Fault::decode_from(info, available, |index| match index {
        0 => mr0,
        1 => mr1,
        2 => mr2,
        3 => mr3,
        // SAFETY: 解码器已校验字数，仅在后备缓冲区存在时才会读取尾部。
        _ => unsafe { IpcBuffer::from_ptr(pointer).mr(index) },
    })
    .map(|fault| (badge, fault))
}
