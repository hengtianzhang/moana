// SPDX-License-Identifier: Apache-2.0
//! 单核心 MCS 系统调用。

mod badge;
mod capability;
mod cnode;
mod debug;
mod dispatch;
mod error;
mod fastpath;
mod fault;
mod fp_context;
mod invocation;
mod ipc;
mod irq;
mod kernel;
mod objects;
mod power_manage;
mod queue;
mod refill;
mod release;
mod sched;
mod sched_objects;
mod tcb;
mod transfer;
mod untyped;
mod vm;
mod vm_objects;

pub(crate) use capability::{
    Capability, CapabilityKind, CapabilitySlot, Mapping, UntypedRegion, lookup_fast, lookup_slot,
};
pub(crate) use debug::DebugContext;
pub(crate) use error::InvocationError;
pub(crate) use fastpath::IpcPath;
pub(crate) use fp_context::FpContext;
pub(crate) use invocation::Invocation;
pub(crate) use kernel::KernelEntry;
#[cfg(test)]
pub(crate) use kernel::TestEntry;
pub(crate) use objects::{
    Endpoint, Notification, Refill, Reply, SchedulingContext, Tcb, TcbSlot, ThreadState,
};
pub(crate) use queue::{ReadyQueue, ReleaseQueue};
pub(crate) use sched::DomainEntry;
pub(crate) use vm_objects::{AsidPool, AsidPoolEntry, IrqState};
