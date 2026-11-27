//! 通过公开接口验证线程局部缓冲区指针。

use core::mem::MaybeUninit;
use core::ptr;
use std::thread;

use moana_std::ipc::{IpcBuffer, ipc_buffer, set_ipc_buffer};

fn buffer() -> Box<MaybeUninit<IpcBuffer>> {
    let mut storage = Box::<IpcBuffer>::new_uninit();
    // SAFETY: Box 提供完整、对齐且独占的存储。
    unsafe { IpcBuffer::init(storage.as_mut_ptr()) };
    storage
}

#[test]
fn ipc_buffer_pointer_is_local_to_each_thread() {
    assert!(ipc_buffer().is_null());
    let mut storage = buffer();
    let pointer = storage.as_mut_ptr();
    // SAFETY: 宿主线程已有 TLS；这里只保存和比较指针，不执行系统调用。
    unsafe { set_ipc_buffer(pointer) };
    assert_eq!(ipc_buffer(), pointer);

    thread::spawn(|| {
        assert!(ipc_buffer().is_null());
        let mut storage = buffer();
        let pointer = storage.as_mut_ptr();
        // SAFETY: 子线程已有独立 TLS；后备内存在此期间保持有效，不执行系统调用。
        unsafe { set_ipc_buffer(pointer) };
        assert_eq!(ipc_buffer(), pointer);
        // SAFETY: 清除当前线程的指针，随后释放后备内存。
        unsafe { set_ipc_buffer(ptr::null_mut()) };
        assert!(ipc_buffer().is_null());
    })
    .join()
    .unwrap();

    assert_eq!(ipc_buffer(), pointer);
    // SAFETY: 清除当前线程的指针，随后释放后备内存。
    unsafe { set_ipc_buffer(ptr::null_mut()) };
    assert!(ipc_buffer().is_null());
}
