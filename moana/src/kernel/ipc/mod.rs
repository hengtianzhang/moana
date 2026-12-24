// SPDX-License-Identifier: Apache-2.0
//! Kernel IPC waiting, pairing, notification, reply, and message passing.

mod buffer;
mod endpoint;
mod notification;
mod reply;
mod transfer;
mod wait;

pub(crate) use endpoint::PendingSend;
pub(crate) use transfer::{ExtraCaps, ResolvedExtraCaps};
