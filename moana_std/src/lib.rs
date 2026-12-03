//! Moana 用户态的能力调用与程序运行支持。
//!
//! [`ipc::send0`]–[`ipc::send4`] 的后缀指定传入的寄存器 MR 数量，
//! [`ipc::recv0`]–[`ipc::recv4`] 的后缀指定保留的寄存器 MR 数量。
//! [`ipc::call2_1`] 发送两个寄存器 MR，保留回复的 MR0，并返回 badge 和消息头。
//! 消息头的 `nr_mrs` 记录全部消息字。发送长消息时选用接收四个 MR 参数的函数，
//! 并将 MR4 起的消息字写入 IPC buffer。
//! 接收函数保留原始消息头，返回的 MR 须在其 `nr_mrs` 范围内才有效。
//! 这些函数直接传递寄存器消息字，不访问 TLS 或搬运 IPC buffer。
//! 通过 [`ipc::ipc_buffer`] 获取缓冲区地址，使用 [`ipc::IpcBuffer`] 组装消息。
//! [`tls::TlsImage`] 提供静态 TLS 模板布局与初始化，运行库不分配内存。
//! 普通线程由创建者初始化 TLS，并设置 [`cap::UserContext::integer`] 中的 `tpidr_el0`。
//! 创建者在目标线程的 PC、SP、TP 全部配置完成后启动线程，TP 使用目标地址空间的地址。
//! TLS 区域由目标线程独占并保持有效；线程开始使用原生 TLS 后不再改变自身 TP。
//! 调度切换保存、恢复同一线程的 TP，不改变该线程的 TLS 基址。
//! 能力函数直接编码参数并执行调用，例如 [`cap::cnode_copy`]、[`cap::untyped_retype`]、
//! [`cap::tcb_configure`]。
//! 系统调用只在 `AArch64` 裸机用户态目标执行。
//! 系统调用和启动接口在其他目标上可编译，执行时触发 `unreachable!()`。
//! [`section`] 提供当前用户镜像的节边界。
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

mod panic;
mod rt;
mod sys;

pub mod boot;
pub mod cap;
pub mod ipc;
pub mod sched;
pub mod section;
pub mod tls;

pub use moa_align as align;
pub use moa_barrier as barrier;
pub use moa_bitflags as bitflags;
pub use moa_cpio as cpio;
pub use moa_elf as elf;
pub use moa_mmio as mmio;
pub use moa_rt_std_macros::{exit, main, panic};
pub use moa_sizes as sizes;
pub use moa_sync as sync;
pub use moa_types as types;
#[doc(hidden)]
pub use rt::{__prepare_tls, __start, __tls_base};
pub use rt::{ExitCode, Termination};
