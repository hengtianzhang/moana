// SPDX-License-Identifier: Apache-2.0
//! Thread control methods.

use moa_bitflags::bitflags;
use moa_types::{newtype, repr_enum};

newtype! {
    /// Thread priority from 0 (lowest) to 255 (highest).
    ///
    /// Not truncated at construction. The kernel handles complete message words and performs MCP
    /// authorization checks via the TCB.
    pub struct Priority(u64);
}

impl Priority {
    /// Highest thread priority.
    pub const MAX: Self = Self::from(255);
    /// Minimum thread priority.
    pub const MIN: Self = Self::from(0);
}

bitflags! {
    /// Flags for `ReadRegisters`. The kernel ignores unknown bits.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
    pub struct ReadRegistersFlags: u64 {
        /// Suspend the source thread before reading its registers.
        const SUSPEND_SOURCE = 1;
    }
}

bitflags! {
    /// Flags for `WriteRegisters`. The kernel ignores unknown bits.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
    pub struct WriteRegistersFlags: u64 {
        /// Resume the target thread after writing its registers.
        const RESUME_TARGET = 1;
    }
}

bitflags! {
    /// Flags for `CopyRegisters`. The kernel ignores unknown bits.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
    pub struct CopyRegistersFlags: u64 {
        /// Suspend the source thread before copying its registers.
        const SUSPEND_SOURCE = 1;
        /// Resume the target thread after the copy.
        const RESUME_TARGET = 1 << 1;
    }
}

repr_enum! {
    /// Methods on a [`Tcb`](crate::Tcb) capability.
    ///
    /// Pass the TCB capability in `x0` to [`Syscall::Call`](crate::Syscall::Call). Pass MR0–MR3 in
    /// `x2`–`x5` and MR4 onward in the matching `msg` slots of the caller's IPC buffer. The kernel
    /// validates full message words before narrowing integer arguments.
    ///
    /// The reply sets `x0` to zero and returns an [`ErrorCode`](crate::ErrorCode) in the label. A
    /// successful reply contains only the listed MRs and no capabilities. On failure the MRs carry
    /// error details. Unknown or unsupported labels return `IllegalOperation`. Missing arguments
    /// return `TruncatedMessage`.
    ///
    /// A nullable argument still needs an attached `CPtr` that resolves to an empty slot. Zero has
    /// no special meaning. A nonempty fault, timeout or debug endpoint requires Write and either
    /// `Grant` or `GrantReply`.
    ///
    /// Replacing a capability can delete the previous one and change scheduling queues. Execution
    /// time varies with the work required.
    pub enum TcbOp: u64, start = 1, step = 1 {
        /// Configure the capability space, address space, IPC buffer, and entry register for a
        /// suspended thread.
        ///
        /// ```text
        /// pub fn tcb_configure(tcb: Cap<Tcb>, cnode: Cap<CNode>, cnode_data: CapData,
        ///     vspace: Cap<VSpace>, ipc_buffer: u64, buffer_frame: Cap<Frame>,
        ///     sp: u64, pc: u64, arg0: u64) -> ErrorCode;
        /// ```
        ///
        /// Use `MessageInfo::with_caps(1, 3, 5)`. Attached capabilities 0–2 are for `cnode`,
        /// `vspace`, and `buffer_frame`. MR0–MR4 correspond to `cnode_data`, `ipc_buffer`, `sp`,
        /// `pc`, and `arg0` respectively. Write `arg0` to x0. The caller is responsible for setting
        /// up the entry code, stack, and other mappings. Capability and buffer parameters follow
        /// the conventions of [`SetCNode`](Self::SetCNode), [`SetVSpace`](Self::SetVSpace), and
        /// [`SetIpcBuffer`](Self::SetIpcBuffer). The target must be in a suspended state.
        /// Otherwise, return `IllegalOperation`. Start a configured thread using
        /// [`Resume`](Self::Resume).
        Configure,
        /// Set the thread's `CSpace` root capability.
        ///
        /// ```text
        /// pub fn tcb_set_cnode(tcb: Cap<Tcb>, cnode: Cap<CNode>,
        ///     cnode_data: CapData) -> ErrorCode;
        /// ```
        ///
        /// Use `MessageInfo::with_caps(2, 1, 1)`. MR0 is `cnode_data`, accompanied by capability 0
        /// as `cnode`. When `cnode_data` is zero, retain the source guard. Otherwise, set the guard
        /// of the internal root capability according to `CapData`. Returns `IllegalOperation` when
        /// `CNode` is invalid, guard bit count is out of bounds, or derivation is not possible.
        SetCNode,
        /// Set the thread's `VSpace` root capability.
        ///
        /// ```text
        /// pub fn tcb_set_vspace(tcb: Cap<Tcb>, vspace: Cap<VSpace>) -> ErrorCode;
        /// ```
        ///
        /// Use `MessageInfo::with_caps(3, 1, 0)`. Attach `vspace` at index 0. Returns
        /// `IllegalOperation` when `VSpace` has an invalid or unallocated ASID. The caller must
        /// ensure that the IPC buffer continues to map to the same Frame and offset in the new
        /// `VSpace`, or adjust the binding via [`SetIpcBuffer`](Self::SetIpcBuffer).
        SetVSpace,
        /// Set the IPC buffer's backing frame and user virtual address.
        ///
        /// ```text
        /// pub fn tcb_set_ipc_buffer(tcb: Cap<Tcb>, ipc_buffer: u64,
        ///     buffer_frame: Cap<Frame>) -> ErrorCode;
        /// ```
        ///
        /// Use `MessageInfo::with_caps(4, 1, 1)`. Pass `ipc_buffer` in MR0 and attach
        /// `buffer_frame` at index 0. A zero address disables the buffer. The capability slot is
        /// still required, but the kernel ignores the object.
        ///
        /// For a nonzero address, map the same ordinary memory frame into the target at a 1 KiB
        /// boundary and initialize the [`IpcBuffer`](crate::IpcBuffer). The kernel uses the offset
        /// within the page. It neither creates nor checks the user mapping, clears memory or sets
        /// the TLS buffer pointer.
        ///
        /// Sending requires Read. Receiving requires both Read and Write. A misaligned address
        /// returns `AlignmentError`. A device frame or a capability of the wrong type returns
        /// `IllegalOperation`.
        SetIpcBuffer,
        /// Set thread priority.
        ///
        /// ```text
        /// pub fn tcb_set_priority(tcb: Cap<Tcb>, authority: Cap<Tcb>,
        ///     prio: Priority) -> ErrorCode;
        /// ```
        ///
        /// Use `MessageInfo::with_caps(5, 1, 1)`. Pass `prio` in MR0 and attach `authority` at
        /// index 0. The authority TCB's MCP limits the new priority. The target's MCP stays
        /// unchanged and does not limit this operation.
        ///
        /// A non-TCB authority returns `InvalidCapability`. An out-of-range
        /// priority returns `RangeError`.
        SetPriority,
        /// Set the thread's maximum controlled priority (MCP).
        ///
        /// ```text
        /// pub fn tcb_set_mc_priority(tcb: Cap<Tcb>, authority: Cap<Tcb>,
        ///     mcp: Priority) -> ErrorCode;
        /// ```
        ///
        /// Use `MessageInfo::with_caps(6, 1, 1)`. Pass `mcp` in MR0 and attach `authority` at index
        /// 0. Lowering the target's MCP leaves its current priority unchanged.
        ///
        /// A non-TCB authority returns `InvalidCapability`. An MCP above the authority's MCP
        /// returns `RangeError`.
        SetMcPriority,
        /// Set a regular fault endpoint, also serving as a backup endpoint for debugging faults.
        ///
        /// ```text
        /// pub fn tcb_set_fault_endpoint(tcb: Cap<Tcb>, fault_ep: Cap<Endpoint>) -> ErrorCode;
        /// ```
        ///
        /// Use `MessageInfo::with_caps(7, 1, 0)` and attach `fault_ep` at index 0. A null
        /// capability disables ordinary fault delivery. A nonempty endpoint without the required
        /// rights returns `InvalidCapability`.
        SetFaultEndpoint,
        /// Set the endpoint for budget timeout faults.
        ///
        /// ```text
        /// pub fn tcb_set_timeout_endpoint(tcb: Cap<Tcb>, timeout_ep: Cap<Endpoint>) -> ErrorCode;
        /// ```
        ///
        /// Use `MessageInfo::with_caps(8, 1, 0)` and attach `timeout_ep` at index 0. A null
        /// capability or revocation disables timeout fault delivery. Configuration alone neither
        /// triggers a fault nor replenishes the budget. A nonempty endpoint without the required
        /// rights returns `InvalidCapability`.
        SetTimeoutEndpoint,
        /// Set the endpoint for debug faults.
        ///
        /// `pub fn tcb_set_debug_endpoint(tcb: Cap<Tcb>, debug_ep: Cap<Endpoint>) -> ErrorCode;`
        ///
        /// Use `MessageInfo::with_caps(9, 1, 0)` and attach `debug_ep` at index 0. A null
        /// capability or revocation routes debug faults to the ordinary fault endpoint. A nonempty
        /// endpoint without the required rights returns `InvalidCapability`.
        SetDebugEndpoint,
        /// Read registers of a target thread within a specified range.
        ///
        /// ```text
        /// pub fn tcb_read_registers(tcb: Cap<Tcb>, flags: ReadRegistersFlags,
        ///     start: u64, count: u64) -> (ErrorCode, u64);
        /// ```
        ///
        /// Use `MessageInfo::new(10, 3)`. Pass `flags`, `start` and `count` in MR0–MR2. Set
        /// `SUSPEND_SOURCE` to suspend the target before the read. Otherwise its
        /// run state stays unchanged.
        ///
        /// The kernel copies the selected [`UserContext`](crate::UserContext) words to the caller's
        /// `msg[start..start + count]`, including reserved word 34 if selected. The success reply
        /// carries no MRs. The user wrapper returns `count`.
        ///
        /// An empty or invalid range returns `InvalidArgument`. Reading the caller's own registers
        /// returns `IllegalOperation`. A missing writable buffer returns `TruncatedMessage`.
        ReadRegisters,
        /// Write registers to a target thread within a specified range.
        ///
        /// ```text
        /// pub fn tcb_write_registers(tcb: Cap<Tcb>, flags: WriteRegistersFlags,
        ///     start: u64, count: u64) -> ErrorCode;
        /// ```
        ///
        /// Use `MessageInfo::new(11, 3)`, MR0–MR2 correspond to `flags`, `start`, `count`
        /// respectively. The kernel reads context words from the IPC buffer of the calling thread
        /// at `msg[start..start + count]` with matching indices. When the range covers slot 34, the
        /// word is also written to context. Return `InvalidArgument` for out-of-bounds, and return
        /// `TruncatedMessage` when a non-empty write lacks a readable buffer. An empty write only
        /// processes `RESUME_TARGET` and needs no buffer. Successful reply contains no message
        /// word. Writing to itself returns `IllegalOperation`. The kernel clears
        /// restricted register bits.
        WriteRegisters,
        /// Copy the register state of one thread to another within the kernel.
        ///
        /// ```text
        /// pub fn tcb_copy_registers(tcb: Cap<Tcb>, source: Cap<Tcb>,
        ///     flags: CopyRegistersFlags, start: u64, count: u64) -> ErrorCode;
        /// ```
        ///
        /// Use `MessageInfo::with_caps(12, 1, 3)`, with capability 0 set to `source`. MR0–MR2
        /// correspond to `flags`, `start`, and `count` respectively. Interpret the range as word
        /// indices in [`UserContext`](crate::UserContext). Copy slot 34 as usual if the range
        /// includes it. Handle only suspension and resumption flags for empty ranges or when source
        /// and destination are the same. Both source and destination can be the calling thread.
        /// After copy, the kernel clears restricted register bits according to the target thread's
        /// rules. Floating-point context is managed separately. Return `InvalidArgument` for
        /// invalid range, return `InvalidCapability` if source is not a TCB.
        CopyRegisters,
        /// Suspend the thread and cancel its current IPC wait.
        ///
        /// `pub fn tcb_suspend(tcb: Cap<Tcb>) -> ErrorCode;`
        ///
        /// Use `MessageInfo::new(13, 0)`. Suspending an already suspended thread can succeed. A
        /// thread that suspends itself needs another thread to resume it. Suspension preserves the
        /// TCB and its capability.
        Suspend,
        /// Unblock the thread and put it into a runnable state.
        ///
        /// `pub fn tcb_resume(tcb: Cap<Tcb>) -> ErrorCode;`
        ///
        /// Use `MessageInfo::new(14, 0)`. A running thread continues without restarting. Resume
        /// cancels pending IPC without reporting a successful transfer. The thread still needs
        /// budget and must be eligible to run.
        Resume,
        /// Let a notification wake a thread waiting to receive on an endpoint.
        ///
        /// `pub fn tcb_bind_notification(tcb: Cap<Tcb>, ntfn: Cap<Notification>) -> ErrorCode;`
        ///
        /// Use `MessageInfo::with_caps(15, 1, 0)` and attach `ntfn` at index 0. The caller needs
        /// Read access. The thread must have no bound notification, and the notification must have
        /// no bound thread or waiting receiver. Violations return `IllegalOperation`.
        ///
        /// Pending signals are allowed. Binding preserves the notification's scheduling context and
        /// leaves a thread waiting for a `Call` reply blocked.
        BindNotification,
        /// Unbind the notification object from the thread.
        ///
        /// `pub fn tcb_unbind_notification(tcb: Cap<Tcb>) -> ErrorCode;`
        ///
        /// Use `MessageInfo::new(16, 0)`. Return `IllegalOperation` when not bound. Do not clear
        /// the badge or its bound SC in the notification.
        UnbindNotification,
    }
}
