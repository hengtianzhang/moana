//! 本核的运行状态。
mod global;
mod scheduler;

pub(crate) use global::{KERNEL, KernelState};

pub(crate) use crate::syscall::Tcb;
