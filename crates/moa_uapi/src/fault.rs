// SPDX-License-Identifier: Apache-2.0
//! Kernel fault message and response convention.

use moa_time::TimeNs;
use moa_types::repr_enum;

use crate::{BreakpointId, BreakpointType, LookupError};

repr_enum! {
    /// Message tag received at the fault endpoint.
    ///
    /// Common faults are reported via the fault endpoint of the TCB. Prioritize debugging endpoints
    /// for fault debugging. Fall back to regular fault endpoints if the debugging endpoint is
    /// unavailable. Timeout faults are reported only through the timeout endpoint. When the timeout
    /// endpoint is unavailable, the thread waits for budget replenishment. The receiver must
    /// provide a Reply to preserve fault threads. If no reply relationship is available, the fault
    /// thread stops. Reply label zero indicates restore, non-zero indicates stop. Fault replies do
    /// not pass capability.
    pub enum FaultLabel: u64 {
        /// Capability fault: MR0 is the faulting PC, MR1 is the capability address, MR2 is the
        /// receive tag, MR3 is encoded according to [`LookupError`], excluding the
        /// `FailedLookup` source tag.
        Capability = 1,
        /// Unknown syscall: MR0–MR8 correspond to x0–x8, MR9 and MR10 hold the fault PC and SP.
        /// Zero label reply updates the valid MR prefix in the same order. Unreturned registers are
        /// retained.
        /// Fault PC points to SVC. After simulating the call, increment the return PC by four.
        /// Otherwise, retry the original call.
        UnknownSyscall = 2,
        /// User exception: MR0 is PC, MR1 is SP, MR2 is SPSR, MR3 is ESR.
        /// Zero label reply uses MR0–MR2 to update PC, SP, and SPSR with valid prefixes.
        UserException = 3,
        /// Timeout budget: MR0 is the badge configured for SC, MR1 is the consumed nanosecond
        /// count.
        /// The zero label response updates the prefix sequentially in the order of PC, SP, SPSR,
        /// x0–x30, `TPIDR_EL0`, `TPIDRRO_EL0`, without automatically replenishing the budget.
        Timeout = 4,
        /// Debug fault: MR0 is PC, MR1 is `BreakpointType`, MR2 is trigger address, MR3 is
        /// breakpoint ID. Zero indicates no corresponding configuration. Zero label returns
        /// available when MR0 is updated to PC.
        /// User space reports a `BRK` with [`BreakpointType::Instruction`], triggered at PC with ID
        /// [`BreakpointId::NONE`]. The debugger handles instruction saving, rewriting, and
        /// restoration, and synchronizes fetch via target execution mapping after each rewrite.
        Debug = 5,
        /// Address space fault: MR0 is PC, MR1 is FAR, MR2 is ESR, MR3 is instruction access flag.
        /// Zero label reply retries at original PC. MR0 may specify a new PC.
        Vm = 6,
    }
}

/// Decoded fault details, fields stored by value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// Capability lookup failure.
    Capability {
        /// Faulting instruction address.
        pc: u64,
        /// Find a failed capability address.
        address: u64,
        /// Does it occur during a receive operation.
        receive: bool,
        /// Reason for capability lookup failure.
        reason: LookupError,
    },
    /// Unknown system call.
    UnknownSyscall {
        /// Registers x0–x7 on fault.
        args: [u64; 8],
        /// System call number in x8.
        number: u64,
        /// SVC instruction address.
        pc: u64,
        /// User stack pointer.
        sp: u64,
    },
    /// User space exception.
    UserException {
        /// Faulting instruction address.
        pc: u64,
        /// User stack pointer.
        sp: u64,
        /// Saved program state.
        spsr: u64,
        /// Exception composite register value.
        esr: u64,
    },
    /// Scheduling budget timeout.
    Timeout {
        /// Badge configured for scheduling context.
        badge: u64,
        /// Number of nanoseconds consumed.
        consumed_ns: TimeNs,
    },
    /// Debugging a failure.
    Debug {
        /// Faulting instruction address.
        pc: u64,
        /// Breakpoints, watchpoints, or step types.
        kind: BreakpointType,
        /// Address that triggers a debug fault.
        address: u64,
        /// ID of the breakpoint hit, or [`BreakpointId::NONE`] if no configuration matches.
        id: BreakpointId,
    },
    /// Address space fault.
    Vm {
        /// Faulting instruction address.
        pc: u64,
        /// Faulting address in FAR.
        address: u64,
        /// Exception composite register value.
        esr: u64,
        /// Whether triggered by fetch.
        instruction: bool,
    },
}
