// SPDX-License-Identifier: Apache-2.0
//! Cache maintenance for address space.

use moa_types::repr_enum;

repr_enum! {
    /// Methods on a [`VSpace`](crate::VSpace) capability.
    ///
    /// Pass the target capability in `x0` to [`Syscall::Call`](crate::Syscall::Call). The reply
    /// label carries an [`ErrorCode`](crate::ErrorCode). On success, `x0` is zero and the reply
    /// contains no message words or capabilities. All methods' MR0, MR1 are virtual addresses
    /// `start`, `end`, representing a non-empty half-open interval. The `VSpace` must have an ASID
    /// allocated. The range must not cross a leaf mapping boundary containing `start`. If `start`
    /// has no leaf mapping, succeed immediately and do not proceed to check
    /// subsequent pages within the range.
    ///
    /// Unknown label or access to kernel regions returns `IllegalOperation`, insufficient
    /// parameters return `TruncatedMessage`. Empty or reversed intervals return `InvalidArgument`,
    /// cross-leaf mapping returns `RangeError`. Invalid `VSpace` capability returns
    /// `InvalidCapability`, ASID lookup failure returns `FailedLookup`. Large-range requests can be
    /// maintained in batches and preempted between batches. On successful return, the entire
    /// interval has been maintained. The caller must coordinate with other accesses and mappings
    /// within this range. On continuation, if the mapping becomes invalid or inconsistent with the
    /// original mapping, the call returns a mapping error. Effects from the completed batch are
    /// preserved. The range boundaries may affect adjacent bytes within the same cache line. Page
    /// mapping is handled by [`FrameOp::Map`](crate::FrameOp::Map), and is not
    /// part of the `VSpace` methods.
    pub enum VSpaceOp: u64, start = 1, step = 1 {
        /// Write dirty data cache back to a consistency point.
        ///
        /// `pub fn vspace_clean_data(vspace: Cap<VSpace>, start: u64, end: u64) -> ErrorCode;`
        ///
        /// Use `MessageInfo::new(1, 2)`, MR0, MR1 are `start`, `end`.
        CleanData,
        /// Invalidate data cache.
        ///
        /// `pub fn vspace_invalidate_data(vspace: Cap<VSpace>, start: u64, end: u64) -> ErrorCode;`
        ///
        /// Use `MessageInfo::new(2, 2)`, with MR0, MR1 set to `start`, `end`. The `AArch64` EL1
        /// requires the leaf mapping to be writable. Otherwise, it returns `IllegalOperation`.
        /// Dirty data within a range may be lost. Callers must coordinate access
        /// with other CPUs or devices.
        InvalidateData,
        /// Write back dirty data and invalidate the data cache.
        ///
        /// ```text
        /// pub fn vspace_clean_invalidate_data(vspace: Cap<VSpace>, start: u64,
        ///     end: u64) -> ErrorCode;
        /// ```
        ///
        /// Use `MessageInfo::new(3, 2)`, MR0, MR1 are `start`, `end`.
        CleanInvalidateData,
        /// Write data to a unified point and invalidate the corresponding instruction cache.
        ///
        /// ```text
        /// pub fn vspace_unify_instruction(vspace: Cap<VSpace>, start: u64, end: u64) -> ErrorCode;
        /// ```
        ///
        /// Use `MessageInfo::new(4, 2)`, MR0, MR1 are `start`, `end`. This core synchronizes
        /// instruction fetch from specified user VA. When multiple execution aliases exist,
        /// synchronization should be performed separately. Cross-core publication and execution of
        /// shared code is coordinated by the application.
        UnifyInstruction,
    }
}
