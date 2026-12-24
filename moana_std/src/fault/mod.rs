//! Receive messages delivered by the kernel to a fault injection endpoint.
//!
//! [`recv_fault`] Receive any kind of fault.
//! Dedicated debug and timeout endpoints use [`recv_fault_debug`] and [`recv_fault_timeout`].
//! When sharing endpoints with business logic, first use [`recv_call4`](crate::ipc::recv_call4) to
//! receive, verify it's a fault via badge, then pass the received message to [`decode_fault`].

mod debug;
mod message;
mod receive;
mod timeout;

pub use debug::{DebugFault, recv_fault_debug};
pub use message::FaultDecodeError;
pub use moa_uapi::{Fault, FaultLabel};
pub use receive::{decode_fault, recv_fault};
pub use timeout::{TimeoutFault, recv_fault_timeout};
