// SPDX-License-Identifier: Apache-2.0
//! Physical page mapping and cache maintenance.

use moa_types::{newtype, repr_enum};

newtype! {
    /// Physical address, occupies one 64-bit message word. The value itself does not
    /// grant access permissions.
    pub struct PhysAddr(u64);
}

repr_enum! {
    /// Methods on a [`Frame`](crate::Frame) capability.
    ///
    /// Pass the target capability in `x0` to [`Syscall::Call`](crate::Syscall::Call). The reply
    /// label carries an [`ErrorCode`](crate::ErrorCode) and `x0` is zero. Successful replies
    /// contain only the listed MRs and no capabilities. On failure, the MRs carry error details.
    /// Unknown labels return `IllegalOperation`. Missing arguments return `TruncatedMessage`. Each
    /// Frame capability records only one mapping. Derived copies retain the physical page and
    /// permissions, clear the mapping record, and can be used to establish other mappings. Copying
    /// a capability does not copy physical memory.
    ///
    /// All four cache methods take the byte offsets `start` and `end` within the page in MR0 and
    /// MR1. They require `0 <= start < end <= page_size` and otherwise return `InvalidArgument`.
    /// The capability must record the currently valid mappings. If no mapping exists, return
    /// `IllegalOperation`, if the ASID is invalid, return `FailedLookup`, and if the leaf mapping
    /// does not match the capability record, return `InvalidCapability`.
    /// Cache maintenance for device mapping returns `IllegalOperation`.
    /// Large-range requests can be maintained in batches and preempted between batches. On
    /// successful return, the entire interval has been maintained.
    /// The caller must coordinate with other accesses and mappings within this range. On
    /// continuation, if the mapping becomes invalid or inconsistent with the original mapping, the
    /// call returns a mapping error. Effects from the completed batch are preserved.
    /// The range boundaries may affect adjacent bytes within the same cache line.
    pub enum FrameOp: u64, start = 1, step = 1 {
        /// Establish or update a physical page mapping.
        ///
        /// ```text
        /// pub fn page_map(frame: Cap<Frame>, vspace: Cap<VSpace>, vaddr: u64, rights: CapRights,
        ///     attr: VmAttributes) -> ErrorCode;
        /// ```
        ///
        /// Use `MessageInfo::with_caps(1, 1, 3)`. MR0–MR2 are `vaddr`, `rights`, and `attr`, with
        /// capability 0 providing `vspace`. Addresses must be aligned to Frame size, the entire
        /// page lies within the user address space, and the required page table path is already
        /// established. Permissions are constrained by the read and write permissions of the Frame
        /// capability itself. Grant and `GrantReply` do not participate in page permission
        /// calculations. `AArch64` does not support writable user pages. User-writable mappings are
        /// not obtained when read permissions are absent. Memory types and execution permissions
        /// are determined by [`VmAttributes`](crate::VmAttributes). Device Frame uses Device
        /// attributes. Ordinary Frame defaults to ordinary cacheable memory. `NOCACHE` selects
        /// ordinary non-cached memory, `DEVICE` selects device memory. Setting both simultaneously
        /// returns `InvalidArgument`. `UXN` disallows user space execution of regular memory pages;
        /// `DEVICE` mappings are always non-executable.
        ///
        /// Recorded mappings of a capability can only be updated within the same ASID and same
        /// address. Establishing new mappings requires first unmapping or copying the capability.
        /// Leaf slots of the same size, even if already mapped, will be replaced without returning
        /// `DeleteFirst`. Frame capabilities of the replaced mapping may
        /// leave behind invalid records.
        ///
        /// Alignment errors return `AlignmentError`, address overflow or mismatch with original
        /// record returns `InvalidArgument`. Invalid `VSpace` or mismatch with original ASID
        /// returns `InvalidCapability`. ASID lookup failure or page table not at correct level
        /// returns `FailedLookup`.
        /// Page table and TLB maintenance during mapping updates involves variable latency that
        /// cannot be inferred from message length.
        Map,
        /// Unmap the mapping of this capability record.
        ///
        /// `pub fn page_unmap(frame: Cap<Frame>) -> ErrorCode;`
        ///
        /// Use `MessageInfo::new(2, 0)`. Successfully mapped even if not previously mapped. If the
        /// page table entry still corresponds to the same physical page, remove the mapping and
        /// maintain the TLB. Always clear the mapping record of this capability, without revoking
        /// mappings established by other copies, and without releasing the physical page.
        Unmap,
        /// Read the starting address of a physical page.
        ///
        /// `pub fn page_get_address(frame: Cap<Frame>) -> (ErrorCode, PhysAddr);`
        ///
        /// Use `MessageInfo::new(3, 0)`, successful reply sets MR0 to `paddr`. No mapping required.
        /// Physical address does not equal the device's DMA bus address, and DMA
        /// configuration is not performed.
        GetAddress,
        /// Write dirty data within a specified page-range back to a consistency point.
        ///
        /// `pub fn page_clean_data(frame: Cap<Frame>, start: u64, end: u64) -> ErrorCode;`
        ///
        /// Use `MessageInfo::new(4, 2)`, MR0, MR1 are `start`, `end`.
        CleanData,
        /// Invalidate data cache for a specified page-range.
        ///
        /// `pub fn page_invalidate_data(frame: Cap<Frame>, start: u64, end: u64) -> ErrorCode;`
        ///
        /// Use `MessageInfo::new(5, 2)`, with MR0, MR1 set to `start`, `end`. `AArch64` EL1
        /// requires the actual leaf mapping to be writable. Otherwise, it returns
        /// `IllegalOperation`. Dirty data within a range may be lost. Callers must coordinate
        /// access with other CPUs or devices.
        InvalidateData,
        /// Write back and invalidate the specified page-range data cache.
        ///
        /// ```text
        /// pub fn page_clean_invalidate_data(frame: Cap<Frame>, start: u64, end: u64) -> ErrorCode;
        /// ```
        ///
        /// Use `MessageInfo::new(6, 2)`, MR0, MR1 set to `start`, `end`.
        CleanInvalidateData,
        /// Write data to a unified point and invalidate the corresponding instruction cache.
        ///
        /// `pub fn page_unify_instruction(frame: Cap<Frame>, start: u64, end: u64) -> ErrorCode;`
        ///
        /// Use `MessageInfo::new(7, 2)`, MR0, MR1 set to `start`, `end`. This core synchronizes
        /// user VA accesses recorded via this capability. When multiple execution aliases exist,
        /// synchronization should be performed separately. Cross-core publication and execution of
        /// shared code is coordinated by the application.
        UnifyInstruction,
    }
}
