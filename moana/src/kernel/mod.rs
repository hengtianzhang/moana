// SPDX-License-Identifier: Apache-2.0
//! 每核状态、调度、能力、IPC、故障、中断和虚拟内存。

mod cap;
mod fault;
mod ipc;
mod irq;
mod queue;
mod sched;
mod state;
mod vm;

pub(crate) use cap::{
    CSpaceLookup, Cap, CapabilityKind, CapabilitySlot, MdbNode, RawCap, mask_rights,
    resolve_slot_at_depth, update_data,
};
pub(crate) use fault::FaultState;
pub(crate) use ipc::{ExtraCaps, PendingSend, ResolvedExtraCaps};
pub(crate) use irq::spi_is_routed;
pub(crate) use queue::{Badge, Ring, ThreadLinks, WaitQueue};
pub(crate) use sched::{DomainEntry, ReadyDomain, ReadyQueues};
pub(crate) use state::{CpuContext, KERNEL, KernelState};
pub(crate) use vm::{
    CacheProgress, CacheTarget, Mapping, Walk, clear_leaf, find_table_slot, install_entry, walk,
    walk_to_level,
};
