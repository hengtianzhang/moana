// SPDX-License-Identifier: Apache-2.0
//! Error and result types for memblock operations.

use core::result;

use moa_boot::KernelBootStatus;

/// Error in physical memory registration and allocation during boot phase.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MemBlockError {
    /// Empty range, memory category conflict, or invalid allocation size, alignment.
    InvalidRange,
    /// The table entries required for registration or splitting an interval exceed capacity.
    RegionsFull,
    /// No contiguous free region in allocable RAM satisfies the required size and alignment.
    NoMemory,
}

impl From<MemBlockError> for KernelBootStatus {
    fn from(_: MemBlockError) -> Self {
        Self::MEMBLOCK_FAILED
    }
}

/// Result of memblock operations.
pub(crate) type Result<T> = result::Result<T, MemBlockError>;
