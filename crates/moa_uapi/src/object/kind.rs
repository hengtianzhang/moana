// SPDX-License-Identifier: Apache-2.0
//! Kinds of kernel objects that can be created by Untyped.

use moa_types::repr_enum;

repr_enum! {
    /// The target object type for [`UntypedOp::Retype`](crate::UntypedOp::Retype).
    ///
    /// Fixed in number and does not vary with kernel configuration. This enum lists only objects
    /// that can be created via type coercion, with capability control granted during the boot
    /// process.
    /// All three page sizes correspond to a [`Frame`](crate::Frame) capability.
    pub enum ObjectType: u64, start = 0, step = 1 {
        /// An untyped memory block, `object_arg` specifies the number of bytes.
        Untyped,
        /// Capability slot table. `object_arg` is the base-2 logarithm of the number of slots.
        CNode,
        /// Thread control block. A new thread must bind a [`FpContext`](crate::FpContext) before
        /// executing FP/SIMD instructions.
        Tcb,
        /// Hardware debug context for this core. The slot count depends on its breakpoint and
        /// watchpoint resources.
        DebugContext,
        /// Thread's FP/SIMD register context, from this core's private untyped.
        FpContext,
        /// Synchronous IPC rendezvous point.
        Endpoint,
        /// Asynchronous notification object.
        Notification,
        /// Object that preserves the caller and scheduling context reply relationship.
        Reply,
        /// Scheduling context. `object_arg` specifies the total number of
        /// refill records to allocate.
        SchedContext,
        /// Unconfigured interrupt handler objects are enabled after `IrqControl` assigns an INTID.
        IrqHandler,
        /// Unconfigured interprocessor interrupt send object. Size determined by interrupt
        /// controller and boot topology.
        IpiSignal,
        /// Unconfigured 4 KiB ASID pool, enabled after `AsidControl` allocates an ASID range.
        AsidPool,
        /// Root page table of the address space.
        VSpace,
        /// Non-root level page table.
        PageTable,
        /// 4 KiB physical page.
        Page4K,
        /// 2 MiB physical page.
        Page2M,
        /// 1 GiB physical page.
        Page1G,
        /// Unconfigured this core `PMUv3` counter context, from private Untyped.
        PmuContext,
    }
}

impl ObjectType {
    /// The smallest byte size exponent for a single object, base 2.
    pub const MIN_SIZE_BITS: u32 = 4;

    /// Maximum exponent of byte size for a single object, base 2.
    pub const MAX_SIZE_BITS: u32 = 47;
}
