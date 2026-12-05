//! 按内核对象组织的能力调用，遵循 `moa_uapi`。
//!
//! MR0–MR3 直接走寄存器。需要传输额外消息字或能力时访问当前线程的 IPC buffer。
//! 对象方法调用成功时返回具体结果，失败时返回携带详情的 [`Error`]。
//! 通知收发和核间中断发送使用 [`signal`]、[`wait`]、[`try_wait`] 和 [`ipi_signal`]。
//!
//! | 调用 | 成功结果 |
//! | --- | --- |
//! | `untyped_retype` | 新游标 `next_offset`（字节），MR0 |
//! | 配置、映射、删除、绑定等操作 | `()` |
//! | `page_get_address` | `PhysAddr`，MR0 |
//! | `sched_context_consumed`、`sched_context_yield_to` | 纳秒单位的 [`moa_time::TimeNs`]，MR0 |
//! | `debug_set_breakpoint` | `BreakpointId`，MR0 |
//! | `tcb_read_registers` | 实际字数，结果写入 IPC buffer 的 MR0 起 |
//! | `fp_context_read_registers` | 实际字数，结果写入 IPC buffer 的 MR0 起 |
//! | `debug_get_breakpoint` | `BreakpointState`，MR0–MR4 |
//! | [`cpu_state`] | 目标核的 [`CpuState`]，MR0 |
//! | [`suspend`]、[`offline`]、[`online`] | `()` |
//! | [`system_off`]、[`system_reset`] | 成功时不返回 |

mod asid_control;
mod asid_pool;
mod cnode;
mod debug;
mod domain;
mod error;
mod fp_context;
mod frame;
mod ipi;
mod irq_control;
mod irq_handler;
mod notification;
mod page_table;
mod power_control;
mod sched_context;
mod sched_control;
mod tcb;
mod untyped;
mod vspace;

pub use asid_control::{AsidControl, asid_control_configure_pool};
pub use asid_pool::{AsidPool, asid_pool_assign};
pub use cnode::{
    CNode, CapData, CapPath, CapRights, cnode_cancel_badged_sends, cnode_copy, cnode_delete,
    cnode_mint, cnode_move, cnode_mutate, cnode_revoke, cnode_rotate,
};
pub use debug::{
    BreakpointAccess, BreakpointId, BreakpointSize, BreakpointSpec, BreakpointState,
    BreakpointType, DebugContext, debug_bind, debug_get_breakpoint, debug_set_breakpoint,
    debug_unbind, debug_unset_breakpoint,
};
pub use domain::{DomainControl, domain_schedule_configure, domain_schedule_set_start, domain_set};
pub use error::{Error, ErrorCode, LookupError, Result};
pub(crate) use error::{decode_lookup, lookup_words};
pub use fp_context::{
    FpContext, UserFpContext, fp_context_bind, fp_context_read_registers, fp_context_unbind,
    fp_context_write_registers,
};
pub use frame::{
    Frame, PhysAddr, VmAttributes, page_clean_data, page_clean_invalidate_data, page_get_address,
    page_invalidate_data, page_map, page_unify_instruction, page_unmap,
};
pub use ipi::{IpiSignal, ipi_signal};
pub use irq_control::{
    IpiNumber, IrqControl, IrqControlOp, irq_control_configure_handler,
    irq_control_configure_ipi_signal,
};
pub use irq_handler::{
    IrqHandler, irq_handler_ack, irq_handler_clear, irq_handler_set_notification,
};
pub use moa_uapi::{AnyObject, Cap};
pub use notification::{Notification, signal, try_wait, wait};
pub use page_table::{PageTable, page_table_map, page_table_unmap};
pub use power_control::{
    CpuState, PowerControl, PowerControlOp, SuspendMode, cpu_state, offline, online, suspend,
    system_off, system_reset,
};
pub use sched_context::{
    SchedBindable, SchedContext, sched_context_bind, sched_context_consumed, sched_context_unbind,
    sched_context_unbind_object, sched_context_yield_to,
};
pub use sched_control::{SchedContextFlags, SchedControl, SchedParams, sched_control_configure};
pub use tcb::{
    CopyRegistersFlags, Priority, ReadRegistersFlags, Tcb, TcbConfig, UserContext,
    WriteRegistersFlags, tcb_bind_notification, tcb_configure, tcb_copy_registers,
    tcb_read_registers, tcb_resume, tcb_set_cnode, tcb_set_debug_endpoint, tcb_set_fault_endpoint,
    tcb_set_ipc_buffer, tcb_set_mc_priority, tcb_set_priority, tcb_set_timeout_endpoint,
    tcb_set_vspace, tcb_suspend, tcb_unbind_notification, tcb_write_registers,
};
pub use untyped::{ObjectType, Untyped, untyped_retype};
pub use vspace::{
    VSpace, vspace_clean_data, vspace_clean_invalidate_data, vspace_invalidate_data,
    vspace_unify_instruction,
};
