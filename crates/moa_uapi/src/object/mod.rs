// SPDX-License-Identifier: Apache-2.0
//! 内核对象种类与各能力的调用契约。

mod asid_control;
mod asid_pool;
mod cnode;
mod domain;
mod firmware;
mod frame;
mod irq_control;
mod irq_handler;
mod kind;
mod page_table;
mod sched_context;
mod sched_control;
mod tcb;
mod untyped;
mod vspace;

pub use asid_control::AsidControlOp;
pub use asid_pool::AsidPoolOp;
pub use cnode::CNodeOp;
pub use domain::DomainSetOp;
pub use firmware::FirmwareOp;
pub use frame::{FrameOp, PhysAddr};
pub use irq_control::{IrqControlOp, IrqTrigger};
pub use irq_handler::IrqHandlerOp;
pub use kind::ObjectType;
pub use page_table::PageTableOp;
pub use sched_context::SchedContextOp;
pub use sched_control::{SchedContextFlags, SchedControlOp};
pub use tcb::{
    Breakpoint, BreakpointAccess, BreakpointType, CopyRegistersFlags, Priority, ReadRegistersFlags,
    TcbFlags, TcbOp, WriteRegistersFlags,
};
pub use untyped::UntypedOp;
pub use vspace::VSpaceOp;
