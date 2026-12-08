// SPDX-License-Identifier: Apache-2.0
//! 内核对象、专用能力字段和对象调用。

mod asid_control;
mod asid_pool;
mod cnode;
mod debug_context;
mod domain_control;
mod endpoint;
mod fp_context;
mod frame;
mod ipi_signal;
mod irq_control;
mod irq_handler;
mod notification;
mod page_table;
mod power_control;
mod reply;
mod sched_context;
mod sched_control;
mod tcb;
mod untyped;
mod vspace;

pub(crate) use asid_pool::{AsidPool, AsidPoolCap, AsidTable};
pub(crate) use cnode::cnode_guard;
pub(crate) use debug_context::DebugContext;
pub(crate) use endpoint::Endpoint;
pub(crate) use fp_context::FpContext;
pub(crate) use frame::FrameCap;
pub(crate) use ipi_signal::IpiSignalCap;
pub(crate) use irq_handler::{IrqHandlerCap, IrqState};
pub(crate) use notification::Notification;
pub(crate) use page_table::PageTableCap;
pub(crate) use reply::Reply;
pub(crate) use sched_context::{Refill, SchedContext};
pub(crate) use tcb::{Tcb, TcbCap, TcbSlot, ThreadState, sanitize_context};
pub(crate) use untyped::UntypedRegion;
pub(crate) use vspace::VSpaceCap;
