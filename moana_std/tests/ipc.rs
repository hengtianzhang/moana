//! Verify thread-local buffer pointer via public interface.

use core::mem::MaybeUninit;
use core::ptr;
use std::thread;

use moana_std::ipc::{IpcBuffer, ipc_buffer, set_ipc_buffer};

fn buffer() -> Box<MaybeUninit<IpcBuffer>> {
    let mut storage = Box::<IpcBuffer>::new_uninit();
    // SAFETY: Box provides complete, aligned, and exclusive storage.
    unsafe { IpcBuffer::init(storage.as_mut_ptr()) };
    storage
}

#[test]
fn ipc_buffer_pointer_is_local_to_each_thread() {
    assert!(ipc_buffer().is_null());
    let mut storage = buffer();
    let pointer = storage.as_mut_ptr();
    // SAFETY: The main thread already has TLS. Here we only store and compare pointers, without
    // making system calls.
    unsafe { set_ipc_buffer(pointer) };
    assert_eq!(ipc_buffer(), pointer);

    thread::spawn(|| {
        assert!(ipc_buffer().is_null());
        let mut storage = buffer();
        let pointer = storage.as_mut_ptr();
        // SAFETY: The child thread has its own TLS. The backing memory remains valid throughout
        // this interval, and the thread makes no system calls.
        unsafe { set_ipc_buffer(pointer) };
        assert_eq!(ipc_buffer(), pointer);
        // SAFETY: Clear the current thread's pointer before releasing the backing memory.
        unsafe { set_ipc_buffer(ptr::null_mut()) };
        assert!(ipc_buffer().is_null());
    })
    .join()
    .unwrap();

    assert_eq!(ipc_buffer(), pointer);
    // SAFETY: Clear the current thread's pointer before releasing the backing memory.
    unsafe { set_ipc_buffer(ptr::null_mut()) };
    assert!(ipc_buffer().is_null());
}
