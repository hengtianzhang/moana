// SPDX-License-Identifier: Apache-2.0
//! 内核 IPC 的等待、配对、通知、回复及消息传递。

mod buffer;
mod endpoint;
mod notification;
mod reply;
mod transfer;
mod wait;

pub(crate) use endpoint::PendingSend;
pub(crate) use transfer::{ExtraCaps, ResolvedExtraCaps};
