// SPDX-License-Identifier: Apache-2.0
//! Root task startup information, initial capability, and physical memory description.

use core::sync::atomic::{AtomicUsize, Ordering};

pub use moa_uapi::{
    BootLpis, BootMemory, BootMemoryKind, BootSlots, BootTable, HwCap, InitialCap, PhysAddr,
    PhysRange, RootBootInfo,
};

static BOOTARG: AtomicUsize = AtomicUsize::new(0);

/// Return the original startup parameters passed to `_start`, available from the constructor
/// onward.
/// The root task's parameters are the address of [`RootBootInfo`].
pub fn bootarg() -> usize {
    BOOTARG.load(Ordering::Relaxed)
}

pub(crate) fn set_bootarg(argument: usize) {
    BOOTARG.store(argument, Ordering::Relaxed);
}
