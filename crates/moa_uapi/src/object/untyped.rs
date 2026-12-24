// SPDX-License-Identifier: Apache-2.0
//! Object methods of untyped capabilities.

use moa_sizes::Sizes;
use moa_types::repr_enum;

repr_enum! {
    /// Methods on an [`Untyped`](crate::Untyped) capability.
    ///
    /// Set [`MessageInfo::label`](crate::MessageInfo::label) to the method number. Use
    /// [`Syscall::Call`](crate::Syscall::Call) for a reply. A send invokes the same method without
    /// returning its result. Each signature describes the logical arguments and the table gives
    /// their wire locations.
    pub enum UntypedOp: u64 {
        /// Create an object from Untyped and place the new capability into consecutive empty slots
        /// of the target `CNode`.
        ///
        /// ```text
        /// pub fn untyped_retype(untyped: Cap<Untyped>, ty: ObjectType, object_arg: u64,
        ///     dest_root: Cap<CNode>, dest_index: u64, dest_depth: u64, offset: u64,
        ///     count: u64, alignment: u64) -> (ErrorCode, u64);
        /// ```
        ///
        /// `untyped` (`x0`) is the call target, with request message header
        /// `MessageInfo::with_caps(1, 1, 7)`. The calling thread must provide a readable IPC buffer
        /// for the kernel to read MR4–MR6 and the associated capability 0.
        ///
        /// | Word  | Location            | Parameter    | Meaning                          |
        /// | ----- | ------------------- | ------------ | -------------------------------- |
        /// | MR0   | `x2`                | `ty`         | Object type number               |
        /// | MR1   | `x3`                | `object_arg` | Type-specific argument           |
        /// | MR2   | `x4`                | `dest_index` | `CNode` index from the root      |
        /// | MR3   | `x5`                | `dest_depth` | Index bits to resolve (0–64)     |
        /// | MR4   | `msg[4]`            | `offset`     | First destination slot           |
        /// | MR5   | `msg[5]`            | `count`      | Objects and slots to allocate    |
        /// | MR6   | `msg[6]`            | `alignment`  | Alignment in bytes, 0 = default  |
        /// | Cap 0 | `caps_or_badges[0]` | `dest_root`  | Root for the `CNode` lookup      |
        ///
        /// The returned `x0` is zero, and the `x1` label is interpreted according to
        /// [`ErrorCode`](crate::ErrorCode).
        /// Successful reply contains only MR0, returning the offset from the untyped physical start
        /// of the source object to the end of this batch, in bytes, including alignment padding.
        /// Subsequent allocations continue from the current cursor of the source capability.
        /// New capability writes directly to the target slot without going through a reply. On
        /// failure, replies with MR containing error details.
        ///
        /// When `dest_depth` is zero, directly use the `CNode` pointed to by `dest_root`, ignoring
        /// `dest_index`. Otherwise, parse the specified number of bits from `dest_root`, and the
        /// result must be a `CNode`.
        /// A contiguous sequence of `count` slots starting at `offset` must all be empty and not
        /// exceed the boundary of the `CNode`.
        /// The range of `count` is `1..=UntypedOp::MAX_OBJECTS`.
        ///
        /// The meaning of `object_arg` is determined by `ty`.
        ///
        /// - The size of Untyped is in bytes, at least `1 << ObjectType::MIN_SIZE_BITS` bytes, and
        ///   must be a multiple of 8. Default alignment is 8 bytes.
        ///   Must be a power of 2 when size exceeds [`MAX_EXACT_SIZE`](Self::MAX_EXACT_SIZE).
        /// - `SchedContext` requires at least two refill records. Specify the total count,
        ///   including the two base entries.
        /// - `PmuContext` accepts an event capacity from one to the number of programmable counters
        ///   on this core plus one for the dedicated cycle counter.
        /// - `CNode` takes the base-2 logarithm of the slot count. The minimum is 1.
        /// - Other types: The kernel determines the size by type, ignores this parameter, and the
        ///   caller should pass zero.
        ///
        /// All except Untyped, `SchedContext`, and `PmuContext` require `object_arg < 64`. A single
        /// object may occupy at most `1 << ObjectType::MAX_SIZE_BITS` bytes. Non-zero `alignment`
        /// must be a power of 2 and at most the maximum number of bytes for a single object. The
        /// kernel aligns the physical start of each object to the larger of the object's default
        /// alignment and the `alignment` value. The `offset` only controls the capability write
        /// position and does not specify a physical memory offset. Aligned gaps are also consumed.
        /// As long as there are derived objects, the previous hole is not reused. After all derived
        /// objects are deleted, the next retype can reset the cursor and reuse the
        /// memory block from the start.
        ///
        /// The kernel object is zeroed and initialized with necessary fields uniformly during
        /// Retype.
        /// Create a sub Untyped that only partitions intervals.
        /// Create frames of any size retain existing content. The party using ordinary RAM is
        /// responsible for initialization.
        /// Devices and shared untyped regions allow only the creation of child untyped or physical
        /// page regions, preserving memory attributes and contents.
        /// The newly created `IrqHandler`, `IpiSignal`, and `AsidPool` can be moved or removed.
        /// These capabilities may only be used, copied, or passed via IPC after successful
        /// configuration.
        /// Does not deliver the capability for this batch upon error response.
        ///
        /// Error:
        ///
        /// - `IllegalOperation`: Invalid method number, or this core does not provide the requested
        ///   hardware debugging or PMU context.
        /// - `TruncatedMessage`: Fewer than seven message words, or missing target `CNode`
        ///   capability.
        /// - `InvalidArgument`: Invalid object type, variable object is too small, or memory
        ///   attributes do not permit creation of this type.
        /// - `RangeError`: Invalid object parameter, alignment, addressing depth, start slot, or
        ///   object count.
        /// - `FailedLookup`: Address lookup of the target `CNode` fails, or the resolution result
        ///   is not a `CNode`.
        /// - `DeleteFirst`: There is a non-empty slot in the target consecutive slots.
        /// - `NotEnoughMemory`: Insufficient remaining space in untyped allocation. MR0 is the
        ///   number of bytes remaining before alignment.
        ///
        /// Lookup of targets with attached capabilities follows the convention of
        /// [`Syscall::Call`](crate::Syscall::Call).
        /// Time taken grows with the number of objects and initialization volume. Preemption is
        /// allowed during large-scale zeroing, and the object count limit should not be interpreted
        /// as a fixed completion time.
        /// On preemption, the kernel temporarily acquires the physical range and the first target
        /// slot.
        /// Other calls may free the reserved entry, or further allocations can be made after the
        /// cursor.
        /// Destroying the thread that initiates the request also releases its reservation.
        Retype = 1,
    }
}

impl UntypedOp {
    /// Maximum exact size of a child Untyped in bytes, encoded in 34 bits in units of eight bytes.
    pub const MAX_EXACT_SIZE: u64 = ((1 << 34) - 1) * u64::SZ_8;

    /// The maximum number of objects that can be created in a single retype call. Batch calls
    /// exceeding this limit must be split.
    pub const MAX_OBJECTS: u64 = 256;
}
