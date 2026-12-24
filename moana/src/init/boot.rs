// SPDX-License-Identifier: Apache-2.0
//! Kernel boot sequence and handoff to the loader.

use moa_boot::{BootInfo, KernelBootStatus};

use super::memblock::{self, Memblock};
use super::{paging, root, state};
use crate::config::KernelConfig;
use crate::{arch, config};

/// Report kernel boot error to the loader and halt this core.
#[cold]
#[moa_sec_macros::init]
pub(crate) fn boot_panic(bootinfo: &BootInfo, status: KernelBootStatus) -> ! {
    bootinfo.report_kernel_status(status);
    arch::__halt()
}

/// This core's Rust entry point, handing over control to the root task after
/// completion of initialization.
///
/// # Safety
///
/// Assembly entry must verify the startup block header, install identity mapping, and disable
/// exceptions. The loader must keep the complete boot block and trailing tables alive until the
/// kernel finishes reading them.
#[doc(hidden)]
#[moa_sec_macros::init]
pub(crate) unsafe extern "Rust" fn start_kernel<C: KernelConfig>(bootinfo: &BootInfo) -> ! {
    // SAFETY: The loader constructs the boot block and trailing tables and keeps them alive as
    // required by the handoff protocol.
    unsafe { config::check_kernel_config::<C>(bootinfo) };

    let mut memblock = Memblock::new();

    // SAFETY: The loader-provided boot block and memory region table are valid.
    unsafe { memblock::init_memblock::<C>(&mut memblock, bootinfo) }
        .unwrap_or_else(|status| boot_panic(bootinfo, status));

    // SAFETY: Physical pages are reserved, exceptions are masked, and the
    // identity mapping remains valid.
    unsafe { paging::init_paging::<C>(&mut memblock, bootinfo) }
        .unwrap_or_else(|status| boot_panic(bootinfo, status));

    // SAFETY: RAM window installed, valid range registered, runtime storage is
    // exclusively owned by this core.
    unsafe { state::init_runtime::<C>(&mut memblock, bootinfo) }
        .unwrap_or_else(|status| boot_panic(bootinfo, status));

    // SAFETY: The root task image is reserved. This core has exclusive access to the
    // allocator and kernel state.
    let mut task = unsafe { root::prepare_root::<C>(&mut memblock, bootinfo) }
        .unwrap_or_else(|status| boot_panic(bootinfo, status));

    memblock::reclaim_boot_memory(&mut memblock, bootinfo)
        .unwrap_or_else(|status| boot_panic(bootinfo, status));

    // SAFETY: Allocation and recycling are complete. The root thread, capability slot, and stack
    // pages are exclusively owned by this core.
    let thread = unsafe { root::init_root::<C>(&mut task, &memblock) };

    // SAFETY: The root thread context and runtime state are both ready, and no
    // kernel state borrow is held.
    unsafe { arch::begin::<C>(thread) }
}
