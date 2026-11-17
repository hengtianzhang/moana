//! 内部系统调用层，不访问 IPC buffer 或解释对象协议。

mod arch;
mod notification;
mod syscall;

pub(crate) use notification::{sgi_signal, signal, try_wait, wait};
pub(crate) use syscall::{
    call, recv, recv_call, reply_recv_call, send, try_recv, try_recv_call, try_send, try_send_recv,
    try_send_recv_call, yield_budget,
};
