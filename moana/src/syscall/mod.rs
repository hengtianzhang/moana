// SPDX-License-Identifier: Apache-2.0
//! System call entry point, fast path, and request/response for object calls.

mod dispatch;
mod error;
mod fastpath;
mod invocation;

pub(crate) use dispatch::SyscallState;
pub(crate) use error::{InvocationError, Result, failed_lookup, invalid_cap, write_lookup_error};
pub(crate) use fastpath::{IpcHandoff, IpcPath, ReceiveTarget, ReplyReceiveTarget};
pub(crate) use invocation::Invocation;
