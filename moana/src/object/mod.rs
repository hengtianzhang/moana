// SPDX-License-Identifier: Apache-2.0
//! Kernel objects, dedicated capability fields, and object calls.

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
mod pmu_context;
mod pmu_control;
mod power_control;
mod reply;
mod sched_context;
mod sched_control;
mod tcb;
mod untyped;
mod vspace;

pub(crate) use asid_control::AsidControlCap;
pub(crate) use asid_pool::{AsidPool, AsidPoolCap, AsidTable};
pub(crate) use cnode::CNodeCap;
pub(crate) use debug_context::{DebugContext, DebugContextCap};
pub(crate) use domain_control::DomainControlCap;
pub(crate) use endpoint::{Endpoint, EndpointCap};
pub(crate) use fp_context::{FpContext, FpContextCap};
pub(crate) use frame::FrameCap;
pub(crate) use ipi_signal::IpiSignalCap;
pub(crate) use irq_control::IrqControlCap;
pub(crate) use irq_handler::{IrqHandlerCap, IrqState, IrqStatus};
pub(crate) use notification::{Notification, NotificationCap};
pub(crate) use page_table::{PageTableCap, PageTableMapping};
pub(crate) use pmu_context::{PmuContext, PmuContextCap};
pub(crate) use pmu_control::PmuControlCap;
pub(crate) use power_control::PowerControlCap;
pub(crate) use reply::{Reply, ReplyCap};
pub(crate) use sched_context::{Refill, SchedContext, SchedContextCap};
pub(crate) use sched_control::SchedControlCap;
pub(crate) use tcb::{Tcb, TcbCap, TcbSlot, ThreadState};
pub(crate) use untyped::{RetypeProgress, UntypedCap};
pub(crate) use vspace::VSpaceCap;
