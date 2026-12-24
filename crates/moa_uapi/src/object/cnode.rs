// SPDX-License-Identifier: Apache-2.0
//! Slot operations for the `CNode` capability.

use moa_types::repr_enum;

/// The bit width of the complete capability address.
pub const CAP_ADDRESS_BITS: u64 = u64::BITS as u64;

repr_enum! {
    /// Methods on a root [`CNode`](crate::CNode).
    ///
    /// Pass the root capability address in `x0` and the method number in the label of `x1`. Use
    /// [`Syscall::Call`](crate::Syscall::Call) for a reply. A send invokes the method without
    /// returning its result. The signatures below describe logical arguments. Pass MR0–MR3 in
    /// `x2`–`x5` and MR4 onward in the matching `msg` slots of the caller's IPC buffer.
    ///
    /// # Slot addressing
    ///
    /// The kernel looks up `root` in the caller's `CSpace`, then walks the low `depth` bits of
    /// `index` from that root. Each level checks its guard and consumes the bits needed to select a
    /// slot. Lookup must consume exactly `depth` bits. Different roots or indices can resolve to
    /// the same physical slot.
    ///
    /// Pass `depth` as a full word in the range 1 through
    /// [`CAP_ADDRESS_BITS`](crate::CAP_ADDRESS_BITS). A `CNode` ignores the four-bit
    /// [`CapRights`](crate::CapRights) mask. Copying with `CapRights::NONE` leaves the copy
    /// writable and able to address the same slots.
    ///
    /// # Replies and errors
    ///
    /// The reply sets `x0` to zero and carries an [`ErrorCode`](crate::ErrorCode) in the label of
    /// `x1`. On success the label is `NoError` and `nr_mrs`, `extra_caps` and `caps_unwrapped` are
    /// zero. On failure the MRs carry details. No reply transfers a capability.
    ///
    /// - `IllegalOperation` indicates an unknown label.
    /// - `TruncatedMessage` indicates missing words or capabilities.
    /// - `RangeError` indicates a depth of zero or more than the address width.
    /// - `FailedLookup` indicates a failed lookup relative to the root.
    ///
    /// Lookup of the target and attached capabilities follows the syscall fault rules. If several
    /// checks fail, the order in which errors surface is unspecified.
    ///
    /// # Execution time
    ///
    /// Copy, move and rotate touch a fixed number of slots. Lookup cost depends on the number of
    /// levels traversed. Delete and revoke scale with the number of capabilities and objects to
    /// clean up. Long operations include preemption points. Cancelling sends requires scanning the
    /// endpoint's send queue. None of these operations guarantees a fixed latency.
    pub enum CNodeOp: u64, start = 1, step = 1 {
        /// Derive a capability to a target empty slot and restrict privileges by mask.
        ///
        /// ```text
        /// pub fn cnode_copy(dest_root: Cap<CNode>, dest_index: u64, dest_depth: u64,
        ///     src_root: Cap<CNode>, src_index: u64, src_depth: u64,
        ///     rights: CapRights) -> ErrorCode;
        /// ```
        ///
        /// `dest_root` is the target of the call, with request message header
        /// `MessageInfo::with_caps(1, 1, 5)`.
        ///
        /// | Parameters                 | Location            |
        /// | -------------------------- | ------------------- |
        /// | `dest_index`, `dest_depth` | MR0, MR1            |
        /// | `src_index`, `src_depth`   | MR2, MR3            |
        /// | `rights`                   | MR4, `msg[4]`       |
        /// | `src_root`                 | `caps_or_badges[0]` |
        ///
        /// The source slot remains unchanged. The target slot acquires a derived capability. The
        /// underlying kernel object is not copied. Badge and `CNode` guard remain unchanged.
        /// Permissions can only be preserved or reduced according to the source capability type's
        /// rules. Whether inheritance is allowed and how metadata is handled depends on
        /// the source capability type.
        ///
        /// The source slot must be non-empty, and the destination slot must be empty. Hence, they
        /// cannot refer to the same slot.
        /// For a generic error, if the source slot is empty, return `FailedLookup`. If the target
        /// is non-empty, return `DeleteFirst`. If capability is not derivable, return
        /// `IllegalOperation`. If Untyped still has derivable descendants, return `RevokeFirst`.
        Copy,
        /// Derive and downgrade, while setting the additional data of the new capability.
        ///
        /// ```text
        /// pub fn cnode_mint(dest_root: Cap<CNode>, dest_index: u64, dest_depth: u64,
        ///     src_root: Cap<CNode>, src_index: u64, src_depth: u64, rights: CapRights,
        ///     data: CapData) -> ErrorCode;
        /// ```
        ///
        /// `dest_root` is the target of the call, with request message header
        /// `MessageInfo::with_caps(2, 1, 6)`.
        ///
        /// | Parameters                 | Location                     |
        /// | -------------------------- | ---------------------------- |
        /// | `dest_index`, `dest_depth` | MR0, MR1                     |
        /// | `src_index`, `src_depth`   | MR2, MR3                     |
        /// | `rights`, `data`           | MR4, MR5, `msg[4]`, `msg[5]` |
        /// | `src_root`                 | `caps_or_badges[0]`          |
        ///
        /// On success, retain the source capability. The destination slot receives a derived
        /// capability with rights reduced by `rights` and `data` applied.
        /// Endpoints and Notifications require the source badge to be zero. The new badge takes the
        /// full value from `data`.
        /// `CNode` sets the guard according to the [`CapData::cnode`](crate::CapData::cnode)
        /// format. The `guard_size` plus slot index bit count must not exceed 64. Other
        /// capabilities interpret or ignore the appended data according to their own rules.
        ///
        /// Slot requirements and derivation errors are similar to [`Copy`](CNodeOp::Copy).
        /// Returns `IllegalOperation` for non-zero source badge, invalid `CNode` guard, or data
        /// update when the capability does not support it.
        Mint,
        /// Move the source capability into the target empty slot.
        ///
        /// ```text
        /// pub fn cnode_move(dest_root: Cap<CNode>, dest_index: u64, dest_depth: u64,
        ///     src_root: Cap<CNode>, src_index: u64, src_depth: u64) -> ErrorCode;
        /// ```
        ///
        /// `dest_root` is the call target, with request message header
        /// `MessageInfo::with_caps(3, 1, 4)`.
        ///
        /// | Parameters                 | Location            |
        /// | -------------------------- | ------------------- |
        /// | `dest_index`, `dest_depth` | MR0, MR1            |
        /// | `src_index`, `src_depth`   | MR2, MR3            |
        /// | `src_root`                 | `caps_or_badges[0]` |
        ///
        /// On success, the source slot is empty, and the destination slot retains the original
        /// capability, with permissions, additional data, and derived relationships unchanged. This
        /// operation does not derive capability, so the source capability does not need
        /// to satisfy copy conditions.
        ///
        /// Returns `FailedLookup` if source slot is empty, otherwise `DeleteFirst` if target is
        /// non-empty.
        /// Returns `DeleteFirst` when both source and target slots are non-empty and identical,
        /// without performing an empty operation successfully.
        Move,
        /// Move capability, while updating associated data.
        ///
        /// ```text
        /// pub fn cnode_mutate(dest_root: Cap<CNode>, dest_index: u64, dest_depth: u64,
        ///     src_root: Cap<CNode>, src_index: u64, src_depth: u64, data: CapData) -> ErrorCode;
        /// ```
        ///
        /// `dest_root` is the call target, with request message header
        /// `MessageInfo::with_caps(4, 1, 5)`.
        ///
        /// | Parameters                 | Location            |
        /// | -------------------------- | ------------------- |
        /// | `dest_index`, `dest_depth` | MR0, MR1            |
        /// | `src_index`, `src_depth`   | MR2, MR3            |
        /// | `data`                     | MR4, `msg[4]`       |
        /// | `src_root`                 | `caps_or_badges[0]` |
        ///
        /// The slot requires and produces the same result as [`Move`](CNodeOp::Move), without
        /// altering permissions or establishing derivation relationships.
        /// A `CNode` may update a guard. Endpoints, notifications, and `PowerControl` do not allow
        /// this operation, even if the new data equals the old badge. Other capabilities handle
        /// additional data according to their own rules.
        ///
        /// Returns `IllegalOperation` if data updates are not accepted by the type or the `CNode`
        /// guard is invalid, aside from mobility errors.
        Mutate,
        /// Move the middle slot to the destination slot, then move the
        /// source slot to the middle slot.
        ///
        /// ```text
        /// pub fn cnode_rotate(dest_root: Cap<CNode>, dest_index: u64, dest_depth: u64,
        ///     pivot_data: CapData, pivot_root: Cap<CNode>, pivot_index: u64, pivot_depth: u64,
        ///     src_data: CapData, src_root: Cap<CNode>, src_index: u64,
        ///     src_depth: u64) -> ErrorCode;
        /// ```
        ///
        /// `dest_root` is the call target, with request message header
        /// `MessageInfo::with_caps(5, 2, 8)`.
        ///
        /// | Parameters                  | Location                                 |
        /// | --------------------------- | ---------------------------------------- |
        /// | `dest_index`, `dest_depth`  | MR0, MR1                                 |
        /// | `pivot_data`, `pivot_index` | MR2, MR3                                 |
        /// | `pivot_depth`               | MR4, `msg[4]`                            |
        /// | `src_data`                  | MR5, `msg[5]`                            |
        /// | `src_index`, `src_depth`    | MR6, MR7, `msg[6]`, `msg[7]`             |
        /// | `pivot_root`, `src_root`    | `caps_or_badges[0]`, `caps_or_badges[1]` |
        ///
        /// The source slot and intermediate slot must be non-empty, and the intermediate slot must
        /// differ from the other two slots. When the destination slot and source slot are
        /// different, the destination slot must be empty. After success, the source slot is
        /// cleared. When the destination slot and source slot are the same, exchange the two
        /// capabilities between the source slot and the intermediate slot. Apply all validations
        /// before committing changes. Never expose a partial, half-completed round-robin state.
        ///
        /// `pivot_data` is applied to the original intermediate slot capability, carried into the
        /// target slot; `src_data` is applied to the original source slot capability, carried into
        /// the intermediate slot. Both data updates follow [`Mutate`](CNodeOp::Mutate) and preserve
        /// permissions and derivation relationships.
        ///
        /// For general errors: if the source slot or intermediate slot is empty, return
        /// `FailedLookup`. If the destination slot is non-empty and independent, return
        /// `DeleteFirst`. If the intermediate slot matches any other slot, or any capability
        /// refuses data update, return `IllegalOperation`.
        Rotate,
        /// Remove a capability and clear its slot.
        ///
        /// ```text
        /// pub fn cnode_delete(slot_root: Cap<CNode>, slot_index: u64,
        ///     slot_depth: u64) -> ErrorCode;
        /// ```
        ///
        /// `slot_root` is the target of the call, with the request message header set to
        /// `MessageInfo::new(6, 2)`. `slot_index` and `slot_depth` are located in MR0 and MR1
        /// respectively, with no attached capability.
        ///
        /// Addressable empty slots are also successfully handled. Deletion removes this capability,
        /// without revoking other copies based on derivation relationships.
        /// Capability association state is cleaned up by object type. When the last capability
        /// reference to an object is removed, the object is also destroyed.
        /// Destroying a TCB or `CNode` might lead to further deletion of the capability it holds,
        /// resulting in a longer cleanup sequence.
        ///
        /// Deleting the root `CNode` does not guarantee recursive reclaiming of the entire
        /// `CSpace`, and may leave unreachable child `CNode`s behind.
        /// To reclaim all objects, delete from leaves to root or revoke the Untyped that covers
        /// them.
        /// If the cleanup process destroys the current thread, the call will not return.
        ///
        /// Generates a general error. On success, the destination slot is cleared, and the clearing
        /// process may be preempted.
        Delete,
        /// Remove revocable derived descendants of the target capability.
        ///
        /// ```text
        /// pub fn cnode_revoke(slot_root: Cap<CNode>, slot_index: u64,
        ///     slot_depth: u64) -> ErrorCode;
        /// ```
        ///
        /// `slot_root` is the target of the call, with the request message header set to
        /// `MessageInfo::new(7, 2)`. `slot_index` and `slot_depth` are located in MR0 and MR1
        /// respectively, with no attached capability.
        ///
        /// Delete descendants according to the kernel's derivation relationship, retaining the
        /// target capability itself. Succeeds for empty slots or when no descendants exist.
        /// Revocation scope may span multiple `CSpace`, but does not imply all capabilities
        /// pointing to the same object. For example, continuing a copy from a derived copy may
        /// result in peer copies, and it cannot be assumed that they are all descendants of that
        /// copy. Object cleanup rules triggered upon deletion of descendants are the same as those
        /// for [`Delete`](CNodeOp::Delete).
        ///
        /// Generates only generic errors. Traversal and deletion operations may be preempted, and
        /// batch rollback is not provided.
        /// If the current thread is destroyed during execution, the call will not return. If the
        /// storage containing the target capability is also destroyed, the revocation may terminate
        /// prematurely. The user must ensure that both the execution thread and the target
        /// capability's storage are not included in any destruction scope.
        Revoke,
        /// Cancel pending sends matching the specified endpoint and badge.
        ///
        /// ```text
        /// pub fn cnode_cancel_badged_sends(slot_root: Cap<CNode>, slot_index: u64,
        ///     slot_depth: u64) -> ErrorCode;
        /// ```
        ///
        /// `slot_root` is the target of the call, with the request message header set to
        /// `MessageInfo::new(8, 2)`. `slot_index` and `slot_depth` are located in MR0 and MR1
        /// respectively, with no attached capability.
        ///
        /// The specified slot must hold an Endpoint capability and simultaneously have Read, Write,
        /// Grant, and `GrantReply` permissions.
        /// The badge is read from the capability and is not passed as a separate parameter. No
        /// cancellation is performed when the badge is zero, and the operation still returns
        /// successfully.
        /// When badge is non-zero, remove all waiters with the same badge from the send queue of
        /// this Endpoint, including those calls that have not yet been delivered. Does not cancel
        /// calls that have already been delivered and are currently awaiting a response.
        /// Cancelled regular senders are restored to a schedulable state. Fault senders are handled
        /// according to fault state.
        /// This operation retains capability and badge, does not return cancellation count, and
        /// does not return cancellation error codes to the sender.
        ///
        /// Returns `IllegalOperation` if the slot is empty, not an Endpoint, or lacks any of the
        /// above permissions.
        CancelBadgedSends,
    }
}
