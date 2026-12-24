//! Loader's multi-core boot resources.

mod bringup;
mod cpu;
mod cputype;
mod psci;

pub(crate) use bringup::{bringup, publish_secondary_online};
pub(crate) use cpu::{MPIDR_AFFINITY_MASK, cpus_init_cpu, this_affinity};
pub(crate) use cputype::CpuType;
pub(crate) use psci::psci_init;
