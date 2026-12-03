//! 本核的运行状态。
mod global;
mod scheduler;

pub(crate) use global::{KERNEL, KernelState};
pub(crate) use scheduler::NUM_DOMAINS;

pub(crate) use crate::syscall::Tcb;
