//! Host runtime configuration for QEMU `virt`.
//!
//! [`Qemu::for_target`] looks up the target's runtime configuration via [`moatargets::TargetId`].
//! `virt` supports a core group, `-cpu` is derived from [`moatargets::CoreGroup::model`].
//! CPU execution limit is constrained by the target processor count. `GICv2` supports up to 8 CPUs.
//!
//! CPU and memory ranges include endpoints, with valid values being `min + n * step`.
//! [`Qemu::args`] accepts integer memory values with optional `K`/`M`/`G`/`T` suffixes indicating
//! binary units. Without a suffix, it is interpreted in MiB. `-smp` outputs a fixed slot, cluster,
//! and thread topology; `maxcpus` equals the number of CPUs available in the current run.
//!
//! [`Qemu::minimum_version`] records the minimum supported version. The machine version is fixed by
//! [`Qemu::machine`].
//! The `secure` and `virtualization` controls enable the availability of the extensions. The
//! firmware and loading method determine the actual entry point.
//! The Moana example loads the loader ELF via the `-kernel` flag, with a default linking address of
//! [`Qemu::KERNEL_LOAD_ADDRESS`].
//! The loader reloads the kernel and root task.

mod config;
mod error;
mod profiles;

pub use config::{Qemu, QemuTopology, Range, Switch};
pub use error::QemuError;
