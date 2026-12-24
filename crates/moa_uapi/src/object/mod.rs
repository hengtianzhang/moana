// SPDX-License-Identifier: Apache-2.0
//! Kernel object types and the calling contracts for each capability.

mod asid_control;
mod asid_pool;
mod cnode;
mod debug;
mod domain;
mod fp_context;
mod frame;
mod irq_control;
mod irq_handler;
mod kind;
mod page_table;
mod pmu;
mod power_control;
mod sched_context;
mod sched_control;
mod tcb;
mod untyped;
mod vspace;

pub use asid_control::AsidControlOp;
pub use asid_pool::AsidPoolOp;
pub use cnode::{CAP_ADDRESS_BITS, CNodeOp};
pub use debug::{
    BreakpointAccess, BreakpointId, BreakpointSize, BreakpointSpec, BreakpointState,
    BreakpointType, DebugContextOp,
};
pub use domain::DomainControlOp;
pub use fp_context::FpContextOp;
pub use frame::{FrameOp, PhysAddr};
pub use irq_control::{IpiNumber, IrqControlOp};
pub use irq_handler::IrqHandlerOp;
pub use kind::ObjectType;
pub use page_table::PageTableOp;
pub use pmu::{PmuContextOp, PmuControlOp, PmuCount, PmuEvent, PmuScope};
pub use power_control::{CpuState, PowerControlOp};
pub use sched_context::SchedContextOp;
pub use sched_control::{SchedContextFlags, SchedControlOp};
pub use tcb::{CopyRegistersFlags, Priority, ReadRegistersFlags, TcbOp, WriteRegistersFlags};
pub use untyped::UntypedOp;
pub use vspace::VSpaceOp;
