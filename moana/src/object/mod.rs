// SPDX-License-Identifier: Apache-2.0
//! 内核对象、专用能力字段和对象调用。

mod asid_pool;
mod cnode;
mod debug;
mod endpoint;
mod fp_context;
mod frame;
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

pub(crate) use asid_pool::{AsidPool, AsidPoolCap, AsidPoolEntry};
pub(crate) use debug::DebugContext;
pub(crate) use endpoint::Endpoint;
pub(crate) use fp_context::FpContext;
pub(crate) use frame::FrameCap;
pub(crate) use irq::{IpiSignalCap, IrqHandlerCap, IrqState};
pub(crate) use notification::Notification;
pub(crate) use reply::Reply;
pub(crate) use sched_context::{Refill, SchedulingContext};
pub(crate) use tcb::{Tcb, TcbCap, TcbSlot, ThreadState, sanitize_context};
pub(crate) use untyped::UntypedRegion;
pub(crate) use vm::{Mapping, VmState};
