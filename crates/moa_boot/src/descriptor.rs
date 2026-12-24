// SPDX-License-Identifier: Apache-2.0
//! Common fields of the page table descriptor in the `AArch64` stage, and the MAIR slot layout
//! passed to the kernel by the loader.

/// A descriptor type for direct mapping of physical page blocks.
pub const DESC_BLOCK: u64 = 0b01;
/// Descriptor type pointing to the next-level page table.
pub const DESC_TABLE: u64 = 0b11;
/// Descriptor type field bit, the least significant bit also indicates validity.
pub const DESC_TYPE_MASK: u64 = 0b11;
/// Descriptor valid bit.
pub const DESC_VALID: u64 = 1;

/// The Inner Shareable attribute of block descriptors.
pub const DESC_INNER_SHAREABLE: u64 = 0b11 << 8;
/// Access flags for block descriptors.
pub const DESC_AF: u64 = 1 << 10;
/// Mark a group of block or page descriptors satisfying continuous mapping constraints.
pub const DESC_CONT: u64 = 1 << 52;
/// Disable EL1 execution.
pub const DESC_PXN: u64 = 1 << 53;
/// EL0 execution is disallowed.
pub const DESC_UXN: u64 = 1 << 54;

const MAIR_DEVICE_NGNRE_INDEX: u64 = 1;
const MAIR_NORMAL_NC_INDEX: u64 = 2;
const MAIR_NORMAL_INDEX: u64 = 4;

/// Select the `AttrIndx` field in the descriptor for Device-nGnRE.
pub const DESC_DEVICE_NGNRE: u64 = MAIR_DEVICE_NGNRE_INDEX << 2;
/// MAIR attribute field for ordinary non-cacheable memory.
pub const DESC_NORMAL_NC: u64 = MAIR_NORMAL_NC_INDEX << 2;
/// The `AttrIndx` field in descriptors selects inner and outer layer WBWA Normal memory.
pub const DESC_NORMAL: u64 = MAIR_NORMAL_INDEX << 2;

/// The loader writes a value to `MAIR_EL1`, and the core retains the same memory attribute slot.
pub const MAIR_ATTR: u64 = (0x04 << (MAIR_DEVICE_NGNRE_INDEX * 8))
    | (0x44 << (MAIR_NORMAL_NC_INDEX * 8))
    | (0xff << (MAIR_NORMAL_INDEX * 8));
