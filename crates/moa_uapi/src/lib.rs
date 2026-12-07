// SPDX-License-Identifier: Apache-2.0
//! Moana 内核与用户态共用的 ABI 类型定义。
//!
//! 本 crate 只定义内核与用户态共同遵守的编号、数据布局和访问协议，
//! 使用 `no_std`，不执行系统调用或特权操作。
//! 系统调用由内核实现，用户态调用桩位于 `moana_std`。
//!
//! 固定宽度整数和显式布局规定当前 ABI 的表示，不代表 1.0 前承诺向后兼容。
//! 修改编号或布局时，必须同步更新内核、用户态及相关工具。
//!
//! 对象方法由能力的实际类型与请求 label 共同选择，各对象的 `Op` 枚举分别从 1 编号。
//! 枚举项中的函数原型描述语义参数，消息字和附带能力的位置以该项契约为准。
//! 使用 [`Syscall::Call`] 获取结果，回复 label 按 [`ErrorCode`] 解码。
//! 成功回复的 `badge`、`extra_caps` 和 `caps_unwrapped` 均为零，
//! `nr_mrs` 只计回复消息字。TCB 和 FP 的寄存器读写直接使用 IPC buffer，
//! 成功时回复零个消息字。
//! 失败时 MR 保存错误详情，不得解释为该方法的成功结果。
//! [`Endpoint`]、[`Notification`]、[`Reply`] 和 [`IpiSignal`] 不定义方法编号，
//! 直接使用现有 syscall，各自的发送、接收和权限契约附在标记类型上。
//! 所有时间参数和结果统一使用纳秒单位的 `moa_time::TimeNs`。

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
    BootMemory, BootMemoryKind, BootSlots, BootTable, InitialCap, PhysRange, RootBootInfo,
};
pub use cap::{
    AnyObject, AsidControl, AsidPool, CNode, Cap, DebugContext, DomainControl, Endpoint, FpContext,
    Frame, IpiSignal, IrqControl, IrqHandler, Notification, PageTable, PowerControl, Reply,
    SchedBindable, SchedContext, SchedControl, Tcb, Untyped, VSpace, Waitable,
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
    ObjectType, PageTableOp, PhysAddr, PowerControlOp, Priority, ReadRegistersFlags,
    SchedContextFlags, SchedContextOp, SchedControlOp, TcbOp, UntypedOp, VSpaceOp,
    WriteRegistersFlags,
};
pub use rights::CapRights;
pub use syscall::Syscall;
pub use vmattr::VmAttributes;
