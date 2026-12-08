// SPDX-License-Identifier: Apache-2.0
//! 每核运行状态、能力、调度、IPC 和故障投递。

mod capability;
mod cpu;
mod cspace;
mod fault;
mod ipc;
mod irq;
mod queue;
mod ready;
mod release;
mod sched;
mod scheduler;
mod state;
mod transfer;

pub(crate) use capability::{Cap, CapabilityKind, RawCap};
pub(crate) use cspace::{CSpaceLookup, CapabilitySlot, MdbNode, resolve_slot_at_depth};
pub(crate) use fault::FaultState;
pub(crate) use ipc::{PendingSend, load_registers, load_word, store_registers, store_word};
pub(crate) use queue::{Badge, Ring, ThreadLinks, WaitQueue};
pub(crate) use sched::DomainEntry;
pub(crate) use state::{KERNEL, KernelState};
