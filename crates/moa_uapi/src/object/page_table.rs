// SPDX-License-Identifier: Apache-2.0
//! Attach and detach non-root page tables.

use moa_types::repr_enum;

repr_enum! {
    /// Methods on a [`PageTable`](crate::PageTable) capability.
    ///
    /// Pass the target capability in `x0` to [`Syscall::Call`](crate::Syscall::Call). The reply
    /// label carries an [`ErrorCode`](crate::ErrorCode). On success, `x0` is zero and the reply
    /// contains no message words or capabilities. Unknown labels return `IllegalOperation`. Missing
    /// arguments return `TruncatedMessage`. Iterating through, zeroing out, and maintaining the TLB
    /// during page table traversal affects execution time.
    pub enum PageTableOp: u64, start = 1, step = 1 {
        /// Attach the page table to the first missing level on the specified virtual address path.
        ///
        /// ```text
        /// pub fn page_table_map(pt: Cap<PageTable>, vspace: Cap<VSpace>, vaddr: u64) -> ErrorCode;
        /// ```
        ///
        /// Use `MessageInfo::with_caps(1, 1, 1)`. Pass `vaddr` in MR0 and attach `vspace` at index
        /// 0. The address space needs an ASID and the table capability must be unmapped. The walk
        /// determines the attachment level and ignores the offset within that level's range. No
        /// range alignment is required.
        ///
        /// An already mapped capability or invalid `VSpace` returns `InvalidCapability`. An address
        /// outside user space returns `InvalidArgument`. ASID lookup failure returns
        /// `FailedLookup`. A leaf mapping or a walk that reaches the last level returns
        /// `DeleteFirst`.
        Map,
        /// Detach the page table and clear its page table entries.
        ///
        /// `pub fn page_table_unmap(pt: Cap<PageTable>) -> ErrorCode;`
        ///
        /// Use `MessageInfo::new(2, 0)`. Only the last capability to the table can detach it. Other
        /// copies must be revoked first or the call returns `RevokeFirst`. Detaching an unattached
        /// table succeeds. The kernel clears the capability's mapping record and performs the
        /// required TLB maintenance.
        ///
        /// Frame and page table capabilities in the detached subtree survive. Their mapping records
        /// may be stale. Unmap each one before reuse. A page table capability can be derived only
        /// while the table is attached.
        Unmap,
    }
}
