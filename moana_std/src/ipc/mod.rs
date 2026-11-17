//! IPC buffer 访问、消息传输和通知操作。

mod buffer;
mod notification;
mod transfer;

pub use buffer::{IpcBuffer, ipc_buffer, set_ipc_buffer};
pub use notification::{Notification, SgiSignal, sgi_signal, signal, try_wait, wait};
pub use transfer::{
    Badge, Endpoint, MessageInfo, Reply, Waitable, call, recv, recv_call, reply, reply_recv_call,
    send, try_recv, try_recv_call, try_send, try_send_recv, try_send_recv_call,
};
