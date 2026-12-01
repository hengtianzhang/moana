//! 内核实例的全局状态、线程调度、时间记账、中断分发与故障处理。

mod fault;
mod global;
mod irq;
mod sched;
mod tcb;
mod time;

pub(crate) use fault::{VmFaultType, fastpath_vm_fault};
pub(crate) use global::KERNEL;
pub(crate) use irq::check_interrupt;
pub(crate) use sched::{activate_thread, schedule};
pub(crate) use tcb::Tcb;
pub(crate) use time::{check_budget, update_timestamp};
