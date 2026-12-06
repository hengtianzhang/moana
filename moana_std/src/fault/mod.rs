//! 接收内核投递到故障端点的消息。
//!
//! [`recv_fault`] 接收任意一种故障。
//! 专用调试和超时端点分别使用 [`recv_fault_debug`] 和 [`recv_fault_timeout`]。
//! 与业务共用端点时，先用 [`recv_call4`](crate::ipc::recv_call4) 接收，
//! 按 badge 确认是故障后，将已收到的消息交给 [`decode_fault`]。

mod debug;
mod message;
mod receive;
mod timeout;

pub use debug::{DebugFault, recv_fault_debug};
pub use message::FaultDecodeError;
pub use moa_uapi::{Fault, FaultLabel};
pub use receive::{decode_fault, recv_fault};
pub use timeout::{TimeoutFault, recv_fault_timeout};
