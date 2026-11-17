//! 当前线程的 IPC buffer 指针，不分配或包装缓冲区。

use core::ptr;

pub use moa_uapi::IpcBuffer;

#[thread_local]
static mut IPC_BUFFER: *mut IpcBuffer = ptr::null_mut();

/// 返回 TLS 中保存的 IPC buffer 用户地址；未设置时为 null。
/// 通过 [`IpcBuffer::from_ptr`] 借用并组装消息，调用前须结束借用。
#[inline(always)]
pub fn ipc_buffer() -> *mut IpcBuffer {
    // SAFETY: TLS 已由程序入口或线程创建者建立，只访问当前线程的指针槽。
    unsafe { IPC_BUFFER }
}

/// 设置当前线程保存的 IPC buffer 指针，不分配、清零或修改内核 TCB。
/// 创建者调用此函数只会修改自身 TLS，不能替另一个线程设置指针。
///
/// # Safety
///
/// 调用时 TLS 必须就绪；非空指针在用于缓冲区访问或能力调用时，
/// 须满足 [`IpcBuffer::from_ptr`] 的条件，并与线程的内核缓冲区绑定一致。
#[inline(always)]
pub unsafe fn set_ipc_buffer(buffer: *mut IpcBuffer) {
    // SAFETY: 当前线程独占自身 TLS，调用者负责缓冲区的有效性及绑定。
    unsafe { IPC_BUFFER = buffer };
}
