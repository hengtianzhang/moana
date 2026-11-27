//! IPC buffer 访问、消息传输和通知操作。

mod buffer;
mod notification;
mod transfer;

pub use buffer::{IpcBuffer, ipc_buffer, set_ipc_buffer};
pub use moa_uapi::{Badge, Endpoint, MessageInfo, Reply, Waitable};
pub use notification::{Notification, SgiSignal, sgi_signal, signal, try_wait, wait};
pub(crate) use transfer::define_transfers;
