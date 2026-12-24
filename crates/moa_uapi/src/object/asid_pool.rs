// SPDX-License-Identifier: Apache-2.0
//! Allocation of address space identifiers.

use moa_types::repr_enum;

repr_enum! {
    /// Methods on an [`AsidPool`](crate::AsidPool) capability.
    ///
    /// Pass the target capability in `x0` to [`Syscall::Call`](crate::Syscall::Call). The reply
    /// label carries an [`ErrorCode`](crate::ErrorCode). On success, `x0` is zero and the reply
    /// contains no message words or capabilities. Unknown labels return `IllegalOperation`. A
    /// missing capability returns `TruncatedMessage`.
    pub enum AsidPoolOp: u64 {
        /// Allocate a non-zero ASID to an unregistered `VSpace`.
        ///
        /// `pub fn asid_pool_assign(pool: Cap<AsidPool>, vspace: Cap<VSpace>) -> ErrorCode;`
        ///
        /// Use `MessageInfo::with_caps(1, 1, 0)`. Attach `vspace` at index 0. On success,
        /// modify the ASID metadata of the `VSpace` capability and register the root page table.
        /// Does not return the ASID number. Only thereafter can the root page table capability be
        /// copied, installed into the TCB, and the child page table be attached
        /// along with frame mapping.
        ///
        /// Returns `InvalidCapability` if there is a `VSpace` type error or the ASID is already
        /// allocated, the pool capability and registration mismatch. Returns `FailedLookup` if the
        /// pool is expired. Returns `DeleteFirst` if no available ASID is available in the pool.
        /// The final deletion of pools and root page tables is responsible for revoking the
        /// associated ASID registrations.
        /// The kernel uses a two-level bitmap to locate the smallest unused ASID, with a fixed
        /// upper bound on the number of bitmap operations required for allocation.
        Assign = 1,
    }
}
