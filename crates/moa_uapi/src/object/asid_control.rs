// SPDX-License-Identifier: Apache-2.0
//! ASID pool configuration.

use moa_sizes::Sizes;
use moa_types::repr_enum;

repr_enum! {
    /// Methods on an [`AsidControl`](crate::AsidControl) capability.
    ///
    /// Pass the target capability in `x0` to [`Syscall::Call`](crate::Syscall::Call). The reply
    /// label carries an [`ErrorCode`](crate::ErrorCode). On success, `x0` is zero. The reply
    /// contains no MR or capability. Lookup of target and attached capability follows syscall fault
    /// rules. Unknown label returns `IllegalOperation`. Insufficient message word or attached
    /// capability returns `TruncatedMessage`.
    pub enum AsidControlOp: u64 {
        /// Allocate an ASID range for an unconfigured ASID pool and enable the capability in-place.
        ///
        /// ```text
        /// pub fn asid_control_configure_pool(ctl: Cap<AsidControl>,
        ///     pool: Cap<AsidPool>) -> ErrorCode;
        /// ```
        ///
        /// Use `MessageInfo::with_caps(1, 1, 0)`. Extra capability 0 is the `pool` created with
        /// [`Retype`](crate::UntypedOp::Retype). An incorrect object type returns
        /// `InvalidCapability` with argument index 0. The pool is configured to return
        /// `IllegalOperation`, and the global pool table is full when returning `DeleteFirst`. Time
        /// taken to find idle ranges varies with the global pool table occupancy.
        ConfigurePool = 1,
    }
}

impl AsidControlOp {
    /// `Retype` allocates the number of bytes for an ASID pool's allocation.
    pub const POOL_SIZE: u64 = u64::SZ_4K;
}
