// SPDX-License-Identifier: Apache-2.0
//! Binding, breakpoints, watches, and single-stepping in debugging context.

use moa_types::{newtype, repr_enum};

repr_enum! {
    /// Types of breakpoints or debugging faults.
    pub enum BreakpointType: u64, start = 0, step = 1 {
        /// Data watchpoint.
        Data,
        /// Breakpoint indication. Reports faults when user space executes
        /// `BRK`, also using this type.
        Instruction,
        /// Single-stepping debug with stop on instruction count.
        SingleStep,
    }
}

repr_enum! {
    /// Type of access that triggers the watchpoint.
    pub enum BreakpointAccess: u64, start = 0, step = 1 {
        /// Read.
        Read,
        /// Write.
        Write,
        /// Read or write.
        ReadWrite,
    }
}

/// Number of bytes monitored by a data watchpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(transparent)]
pub struct BreakpointSize(u64);

impl BreakpointSize {
    /// Monitor 1 byte.
    pub const BYTES_1: Self = Self(1);
    /// Monitor 2 bytes.
    pub const BYTES_2: Self = Self(2);
    /// Monitor 4 bytes.
    pub const BYTES_4: Self = Self(4);
    /// Monitor 8 bytes.
    pub const BYTES_8: Self = Self(8);

    /// Parse the supported size of a data watchpoint in bytes.
    #[inline(always)]
    pub const fn from_bytes(bytes: u64) -> Option<Self> {
        let size = Self(bytes);
        match size {
            Self::BYTES_1 | Self::BYTES_2 | Self::BYTES_4 | Self::BYTES_8 => Some(size),
            _ => None,
        }
    }

    /// Return the number of bytes in the message.
    #[inline(always)]
    pub const fn value(self) -> u64 {
        self.0
    }
}

newtype! {
    /// A breakpoint identifier within a debug context, returned by `SetBreakpoint`.
    pub struct BreakpointId(u64);
}

impl BreakpointId {
    /// No breakpoint configuration for debugging faults, message word is zero.
    pub const NONE: Self = Self::from(0);

    /// No corresponding breakpoint configuration exists.
    #[inline]
    pub const fn is_none(self) -> bool {
        self.value() == Self::NONE.value()
    }
}

/// Set a breakpoint, watchpoint, or step request in a debug context.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BreakpointSpec {
    /// Hardware breakpoint.
    Instruction {
        /// Instruction address.
        addr: u64,
    },
    /// Hardware data watchpoint.
    Data {
        /// Start address of data.
        addr: u64,
        /// Number of bytes to monitor.
        size: BreakpointSize,
        /// The matched access type.
        access: BreakpointAccess,
    },
    /// Trigger a debug fault after executing a specified number of instructions.
    SingleStep {
        /// Number of instructions to execute after resuming.
        count: u64,
    },
}

/// Configuration and enable state read via `GetBreakpoint`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BreakpointState {
    /// Installed hardware instruction breakpoints.
    Instruction {
        /// Instruction address.
        addr: u64,
    },
    /// Installed data watchpoints.
    Data {
        /// Start address of data.
        addr: u64,
        /// Number of bytes to monitor.
        size: BreakpointSize,
        /// The matched access type.
        access: BreakpointAccess,
    },
    /// Step state.
    SingleStep {
        /// Remaining instruction count, zero indicates single-step has stopped.
        remaining: u64,
    },
}

repr_enum! {
    /// Methods of [`DebugContext`](crate::DebugContext). Debug state can also be
    /// configured even when not bound.
    pub enum DebugContextOp: u64, start = 1, step = 1 {
        /// `pub fn debug_bind(debug: Cap<DebugContext>, tcb: Cap<Tcb>) -> ErrorCode;`
        ///
        /// Cap0 is the target TCB with no message word. Both parties must not be bound. Otherwise,
        /// return `IllegalOperation`.
        Bind,
        /// `pub fn debug_unbind(debug: Cap<DebugContext>) -> ErrorCode;`
        ///
        /// No parameters. Unbind, retain hardware configuration and single-step settings.
        /// Returns `IllegalOperation` when not bound.
        Unbind,
        /// Set hardware breakpoint, data watchpoint, or step.
        ///
        /// ```text
        /// pub fn debug_set_breakpoint(debug: Cap<DebugContext>,
        ///     spec: &BreakpointSpec) -> (ErrorCode, BreakpointId);
        /// ```
        ///
        /// Labeled 3, MR0 is [`BreakpointType`]. The MR1 specifies the instruction address. For a
        /// data watchpoint, MR1–MR3 hold the address, size and access type. Supported sizes are 1,
        /// 2, 4 and 8 bytes. Step MR1 indicates the number of non-zero instruction entries.
        /// Repeating the step uses the original ID for re-counting. Successfully replies to MR0
        /// with a non-zero breakpoint ID. Returns `ResourceBusy` when hardware slot is exhausted.
        /// Instruction addresses must be 4-byte aligned. Align watchpoint
        /// addresses to the watchpoint size.
        SetBreakpoint,
        /// Read the current settings for breakpoints, watches, or single-stepping.
        ///
        /// ```text
        /// pub fn debug_get_breakpoint(debug: Cap<DebugContext>,
        ///     id: BreakpointId) -> (ErrorCode, BreakpointState);
        /// ```
        ///
        /// Use `MessageInfo::new(4, 1)`, where MR0 holds the ID. Invalid ID returns
        /// `InvalidArgument`. Reply MR0–MR4 with type, address or remaining steps, size, access
        /// type, enable status. Size and access type apply only to data watchpoints. All other
        /// cases are zero. Enable state coded as 0 or 1 requires a writable
        /// IPC buffer to obtain MR4.
        GetBreakpoint,
        /// Disable and clear configuration, release the ID.
        ///
        /// ```text
        /// pub fn debug_unset_breakpoint(debug: Cap<DebugContext>, id: BreakpointId) -> ErrorCode;
        /// ```
        ///
        /// Use `MessageInfo::new(5, 1)`, where MR0 holds the ID. An invalid ID returns
        /// `InvalidArgument`.
        UnsetBreakpoint,
    }
}
