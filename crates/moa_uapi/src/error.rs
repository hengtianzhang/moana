// SPDX-License-Identifier: Apache-2.0
//! Status codes and error details for kernel object invocations.

use moa_types::repr_enum;

/// Reason for a capability lookup failure.
///
/// In a `FailedLookup` reply, the reason code follows the source or destination tag.
/// Fault messages use the same codes and details. Each field occupies a 64-bit word.
/// The word count includes the code and excludes the tag.
///
/// | Reason              | Code | Words | Details                              |
/// | ------------------- | ---: | ----: | ------------------------------------ |
/// | `InvalidRoot`       | 1    | 1     | —                                    |
/// | `MissingCapability` | 2    | 2     | Bits left                            |
/// | `DepthMismatch`     | 3    | 3     | Bits left, bits needed at this level |
/// | `GuardMismatch`     | 4    | 4     | Bits left, guard value, guard width  |
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LookupError {
    /// Root is not a valid `CNode`.
    InvalidRoot,
    /// A capability is missing along the lookup path.
    MissingCapability {
        /// Number of unresolved address bits.
        bits_left: u8,
    },
    /// The number of bits required at the current level does not match the specified lookup depth.
    DepthMismatch {
        /// Number of unresolved address bits.
        bits_left: u8,
        /// Number of bits required at the current level. Zero when encountering
        /// a non `CNode` prematurely.
        required_bits: u8,
    },
    /// The guard in the address does not match the guard in the capability.
    GuardMismatch {
        /// Number of unresolved address bits.
        bits_left: u8,
        /// Number of guard bits in a capability.
        guard_bits: u8,
        /// Guard value in a capability.
        guard: u64,
    },
}

repr_enum! {
    /// The [`MessageInfo::label`](crate::MessageInfo::label) value of the kernel object reply.
    ///
    /// Successful MR layout is defined by object methods. Error detail layout is seen in each
    /// variant.
    /// Read only the valid message words specified by the reply message header `nr_mrs`.
    pub enum ErrorCode: u64, start = 0, step = 1 {
        /// Operation successful.
        NoError,
        /// Invalid parameter, MR0 is the parameter index.
        InvalidArgument,
        /// Capability is not applicable for this operation, MR0 is the capability parameter index.
        InvalidCapability,
        /// The object does not support this operation, or the current state
        /// does not allow execution.
        IllegalOperation,
        /// Parameter out of allowed range. MR0 and MR1 represent the allowed lower and
        /// upper bounds respectively.
        RangeError,
        /// Address or range does not meet alignment requirements.
        AlignmentError,
        /// Capability lookup failure within an object method.
        ///
        /// MR0 is 1 indicates source lookup, 0 indicates target lookup. MR1 is encoded as
        /// [`LookupError`]. When lookup fails for a target or attached capability address before
        /// entering an object method, handle it according to system call fault rules and do not
        /// generate this error reply.
        FailedLookup,
        /// The request is missing the message word or attached capability required by the method.
        TruncatedMessage,
        /// An object or capability already exists at the target location. It must be deleted first.
        DeleteFirst,
        /// There are still derived capabilities. They must be revoked first.
        RevokeFirst,
        /// Insufficient memory available. MR0 contains the remaining byte count.
        NotEnoughMemory,
        /// The current resource state does not permit this operation. It may be retried after the
        /// state has changed.
        ResourceBusy,
    }
}
