//! Moana 用户态的能力调用与程序运行支持。
//!
//! [`send0`]–[`send4`] 的后缀指定传入的寄存器 MR 数量，
//! [`recv0`]–[`recv4`] 的后缀指定保留的寄存器 MR 数量。
//! [`call2_1`] 发送两个寄存器 MR，保留回复的 MR0，并返回 badge 和消息头。
//! 消息头的 `nr_mrs` 记录全部消息字。发送长消息时选用接收四个 MR 参数的函数，
//! 并将 MR4 起的消息字写入 IPC buffer。
//! 接收函数保留原始消息头，返回的 MR 须在其 `nr_mrs` 范围内才有效。
//! 这些函数直接传递寄存器消息字，不访问 TLS 或搬运 IPC buffer。
//! 需要缓冲区时，通过 [`ipc_buffer`] 获取地址，使用 [`IpcBuffer`] 自行组装消息。
//! [`TlsImage`] 提供静态 TLS 模板布局与初始化，运行库不分配内存。
//! 普通线程由创建者初始化 TLS，并通过 [`UserContext::integer`] 中的 `tpidr_el0` 设置 TP。
//! 创建者在目标线程的 PC、SP、TP 全部配置完成后启动线程，TP 使用目标地址空间的地址。
//! TLS 区域由目标线程独占并保持有效；线程开始使用原生 TLS 后不再改变自身 TP。
//! 调度切换保存、恢复同一线程的 TP，不改变该线程的 TLS 基址。
//! [`cnode_copy`]、[`untyped_retype`]、[`tcb_configure`] 等能力函数直接编码参数并执行调用。
//! 系统调用只在 `AArch64` 裸机用户态目标执行。
//! 系统调用、启动和链接符号接口在其他目标上可编译，执行时触发 `unreachable!()`。
//! TLS 模板初始化和线程局部 IPC buffer 指针读写可在宿主验证。
//!
//! [`main`] 生成的 `_start` 固定在初始栈下方建立 TLS，不依赖初始 TP。
//! TLS 区域位于后续执行栈之外，SP 保持 16 字节对齐，TLS 满足镜像的对齐要求。
//! 不访问 TLS 的 Rust 函数完成模板复制、清零后返回汇编，再设置 TP 并进入运行时。
//! 后续 TLS 地址计算不会越过汇编边界。
//! 用户入口的返回值由 [`Termination`] 转换为 [`ExitCode`]。
//! TLS 就绪后顺序执行 `.init_array`，入口正常返回后逆序执行 `.fini_array`。
//! 析构完成后调用 [`exit`] 标记的退出函数，未定义时携带退出码进入 panic。
//! 这些表只执行显式登记的函数，不自动析构 Rust 静态变量或线程局部变量。
//! 初始 `x0` 原样作为可选的 `usize` 参数传给入口，不解释根任务启动信息。
//! 构造函数若使用缓冲区相关操作，须提前完成内核绑定并设置本线程的 IPC buffer 指针。
//! 当前不定义进程退出、堆分配或线程资源管理协议。
//! 裸机用户态由本库提供 panic handler，通过 [`panic`](macro@panic) 指定处理函数。
//! 默认 panic 跳转到未映射的零页，通过取指故障交给故障处理者。
//!
//! 系统调用可能改变映射、能力和线程状态，因此调用入口为 `unsafe`。
//! 调用者须维护正在执行的 Rust 程序所需的内存、引用及线程上下文不变量。

#![no_std]
#![feature(linkage, macro_metavar_expr_concat, never_type, thread_local)]

mod cap;
mod ipc;
mod linksym;
mod panic;
mod rt;
mod sched;
mod sys;
mod tls;

pub use cap::{
    AnyObject, AsidControl, AsidPool, Breakpoint, BreakpointAccess, BreakpointType, CNode, Cap,
    CapData, CapPath, CapRights, CopyRegistersFlags, DomainSet, Error as CapError, ErrorCode,
    Firmware, Frame, FrameRegisters, IntegerRegisters, IrqControl, IrqHandler, LookupError,
    ObjectType, PageTable, PhysAddr, Priority, ReadRegistersFlags, Result as CapResult,
    SchedBindable, SchedContext, SchedContextFlags, SchedControl, SchedParams, Tcb, TcbConfig,
    TcbFlags, Time, Untyped, UserContext, VSpace, VmAttributes, WriteRegistersFlags,
    asid_control_make_pool, asid_pool_assign, cnode_cancel_badged_sends, cnode_copy, cnode_delete,
    cnode_mint, cnode_move, cnode_mutate, cnode_revoke, cnode_rotate, domain_schedule_configure,
    domain_schedule_set_start, domain_set, firmware_call, irq_control_get,
    irq_control_issue_sgi_signal, irq_handler_ack, irq_handler_clear, irq_handler_set_notification,
    page_clean_data, page_clean_invalidate_data, page_get_address, page_invalidate_data, page_map,
    page_table_map, page_table_unmap, page_unify_instruction, page_unmap, sched_context_bind,
    sched_context_consumed, sched_context_unbind, sched_context_unbind_object,
    sched_context_yield_to, sched_control_configure, tcb_bind_notification, tcb_configure,
    tcb_configure_single_step, tcb_copy_registers, tcb_get_breakpoint, tcb_read_registers,
    tcb_resume, tcb_set_breakpoint, tcb_set_flags, tcb_set_ipc_buffer, tcb_set_mc_priority,
    tcb_set_priority, tcb_set_sched_params, tcb_set_space, tcb_set_timeout_endpoint, tcb_suspend,
    tcb_unbind_notification, tcb_unset_breakpoint, tcb_write_registers, untyped_retype,
    vspace_clean_data, vspace_clean_invalidate_data, vspace_invalidate_data,
    vspace_unify_instruction,
};
pub use ipc::{
    Badge, Endpoint, IpcBuffer, MessageInfo, Notification, Reply, SgiSignal, Waitable, ipc_buffer,
    set_ipc_buffer, sgi_signal, signal, try_wait, wait,
};
pub use linksym::{
    bss_end, bss_start, data_end, data_start, rodata_end, rodata_start, tbss_end, tbss_start,
    tdata_end, tdata_start, text_end, text_start, tls_align,
};
pub use moa_rt_std_macros::{exit, main, panic};
#[doc(hidden)]
pub use rt::{__prepare_tls, __start, __tls_base};
pub use rt::{ExitCode, Termination};
pub use sched::yield_budget;
pub use tls::{Result as TlsResult, TlsError, TlsImage};

ipc::define_transfers!();
