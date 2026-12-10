// SPDX-License-Identifier: Apache-2.0
//! 系统调用入口、快速路径及对象调用的请求和回复。

mod dispatch;
mod error;
mod fastpath;
mod invocation;

pub(crate) use dispatch::SyscallState;
pub(crate) use error::{InvocationError, Result, failed_lookup, invalid_cap, write_lookup_error};
pub(crate) use fastpath::{IpcHandoff, IpcPath, ReceiveTarget, ReplyReceiveTarget};
pub(crate) use invocation::Invocation;
