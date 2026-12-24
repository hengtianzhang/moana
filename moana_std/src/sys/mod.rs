//! Raw syscalls without IPC buffer access or object-specific decoding.

mod arch;
mod ipc;

pub(crate) use arch::syscall;
pub(crate) use ipc::define_ipc;
