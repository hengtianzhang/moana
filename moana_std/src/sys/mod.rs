//! 内部系统调用层，不访问 IPC buffer 或解释对象协议。

mod arch;
mod ipc;

pub(crate) use arch::syscall;
pub(crate) use ipc::define_ipc;
