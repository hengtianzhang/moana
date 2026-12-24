// SPDX-License-Identifier: Apache-2.0
//! Permission mask used for capability operations.

use moa_bitflags::bitflags;

bitflags! {
    /// Capability permission mask, occupying one 64-bit message word.
    ///
    /// Bits 0–3 correspond sequentially to Write, Read, Grant, and `GrantReply`. All other bits are
    /// ignored by the kernel for permission checks.
    /// The mask only restricts the original permissions of the target capability, and does not
    /// grant permissions that the original capability does not have. Each capability type
    /// interprets only the permission bits it supports, without providing a unified access control
    /// applicable to all capabilities.
    /// Grouping of methods for power management capability is defined in
    /// [`required_right`](crate::PowerControlOp::required_right).
    /// `from` preserves the full integer value. Both construction and reading of this value do not
    /// modify the kernel capability.
    /// Use `contains` to check permission bits, for example `rights.contains(CapRights::READ)`.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
    pub struct CapRights: u64 {
        /// Does not request any permissions controllable by a mask.
        const NONE = 0;
        /// Request WRITE permission.
        const WRITE = 1;
        /// Request Read permission.
        const READ = 2;
        /// Request Grant permission.
        const GRANT = 4;
        /// Request `GrantReply` permission.
        const GRANT_REPLY = 8;
        /// Request to retain all four permissions, but effectively still subject to the original
        /// capability restrictions.
        const ALL = Self::WRITE.value()
            | Self::READ.value()
            | Self::GRANT.value()
            | Self::GRANT_REPLY.value();
    }
}

impl CapRights {
    /// Check if the Endpoint permissions allow establishing a Reply call chain.
    ///
    /// Either `GRANT` or `GRANT_REPLY` suffices. Initiating a call still requires `WRITE`, and the
    /// receiver must supply a `Reply` object to establish the call chain.
    #[inline(always)]
    #[must_use]
    pub const fn allows_reply_chain(self) -> bool {
        self.intersects(Self::GRANT.union(Self::GRANT_REPLY))
    }
}
