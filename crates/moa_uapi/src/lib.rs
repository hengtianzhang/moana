// SPDX-License-Identifier: Apache-2.0
//! ABI types shared by the Moana kernel and user space.
//!
//! [`Syscall`] defines syscall numbers and register conventions. User-space syscall
//! stubs live in `moana_std`.
//!
//! The actual capability type and request label select the object method. Each object's `Op` enum
//! starts at 1.
//! Each variant documents the parameters and where to pass message words and extra capabilities.
//! Use [`Syscall::Call`] to obtain the result. Decode the reply label as an [`ErrorCode`].
//! On success, `badge`, `extra_caps` and `caps_unwrapped` are zero. `nr_mrs` counts only reply
//! words. TCB and FP register operations use the IPC buffer directly and return no message words on
//! success.
//! On failure, the MRs contain error details. Do not interpret them as a successful method result.
//! [`Endpoint`], [`Notification`], [`Reply`] and [`IpiSignal`] use syscalls directly and have no
//! method numbers. Their marker types document the send, receive and permission contracts.
//! All time parameters and results use nanosecond units via `moa_time::TimeNs`.

#![no_std]

mod badge;
mod boot;
mod cap;
mod capdata;
mod context;
mod error;
mod fault;
mod ipcbuf;
mod msginfo;
mod object;
mod rights;
mod syscall;
mod vmattr;

pub use badge::Badge;
pub use boot::{
    BootLpis, BootMemory, BootMemoryKind, BootSlots, BootTable, InitialCap, PhysRange, RootBootInfo,
};
pub use cap::{
    AnyObject, AsidControl, AsidPool, CNode, Cap, DebugContext, DomainControl, Endpoint, FpContext,
    Frame, IpiSignal, IrqControl, IrqHandler, Notification, PageTable, PmuContext, PmuControl,
    PowerControl, Reply, SchedBindable, SchedContext, SchedControl, Tcb, Untyped, VSpace, Waitable,
};
pub use capdata::CapData;
pub use context::{UserContext, UserFpContext};
pub use error::{ErrorCode, LookupError};
pub use fault::{Fault, FaultLabel};
pub use ipcbuf::IpcBuffer;
pub use moa_cpucap::HwCap;
pub use msginfo::MessageInfo;
pub use object::{
    AsidControlOp, AsidPoolOp, BreakpointAccess, BreakpointId, BreakpointSize, BreakpointSpec,
    BreakpointState, BreakpointType, CAP_ADDRESS_BITS, CNodeOp, CopyRegistersFlags, CpuState,
    DebugContextOp, DomainControlOp, FpContextOp, FrameOp, IpiNumber, IrqControlOp, IrqHandlerOp,
    ObjectType, PageTableOp, PhysAddr, PmuContextOp, PmuControlOp, PmuCount, PmuEvent, PmuScope,
    PowerControlOp, Priority, ReadRegistersFlags, SchedContextFlags, SchedContextOp,
    SchedControlOp, TcbOp, UntypedOp, VSpaceOp, WriteRegistersFlags,
};
pub use rights::CapRights;
pub use syscall::Syscall;
pub use vmattr::VmAttributes;
