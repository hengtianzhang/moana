// SPDX-License-Identifier: Apache-2.0
//! 每核运行状态、能力、调度、IPC 和故障投递。

mod capability;
mod cspace;
mod fault;
mod global;
mod ipc;
mod irq;
mod queue;
mod ready;
mod release;
mod sched;
mod scheduler;
mod transfer;

pub(crate) use capability::{Cap, CapAddress, CapConfiguration, CapabilityKind, RawCap};
pub(crate) use cspace::{
    CapabilitySlot, lookup_address, lookup_ipc_pair, lookup_slot, root_lookup, slot_lookup,
};
pub(crate) use global::{KERNEL, KernelState};
pub(crate) use ipc::{load_registers, load_word, store_registers, store_word};
pub(crate) use queue::{Badge, Ring, ThreadLinks, WaitQueue};
pub(crate) use sched::DomainEntry;
