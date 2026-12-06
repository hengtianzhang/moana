// SPDX-License-Identifier: Apache-2.0
//! 内核对象、能力和对象调用。

mod asid_pool;
mod capability;
mod cnode;
mod debug;
mod endpoint;
mod fp_context;
mod irq;
mod notification;
mod power_control;
mod refill;
mod reply;
mod sched_context;
mod sched_control;
mod tcb;
mod untyped;
mod vm;

pub(crate) use asid_pool::{AsidPool, AsidPoolEntry};
pub(crate) use capability::{
    Capability, CapabilityKind, CapabilitySlot, Mapping, UntypedRegion, can_reply, lookup_address,
    lookup_ipc_pair, lookup_slot, root_lookup, slot_lookup,
};
pub(crate) use debug::{DebugContext, SOFTWARE_SLOTS, SoftwareBreakpoint};
pub(crate) use endpoint::Endpoint;
pub(crate) use fp_context::FpContext;
pub(crate) use irq::IrqState;
pub(crate) use notification::Notification;
pub(crate) use reply::Reply;
pub(crate) use sched_context::{Refill, SchedulingContext};
pub(crate) use tcb::{Tcb, TcbSlot, ThreadState, sanitize_context};
