// SPDX-License-Identifier: Apache-2.0
//! This core `PMUv3` event, measurement range, and capability operations.

use moa_types::{newtype, repr_enum};

use crate::{Cap, Tcb};

newtype! {
    /// 16-bit event number for Arm PMU.
    ///
    /// Constant names correspond to general events covered by PMCEID, with specific support details
    /// advertised by this core.
    /// The `from` parameter can be used to specify another identifier. The caller must verify the
    /// usage and support according to the actual CPU's manual.
    pub struct PmuEvent(u16);
}

impl PmuEvent {
    // Arm architectural base events defined by PMCEID.
    /// Increment triggered by software write. The kernel does not expose this event.
    pub const SW_INCR: Self = Self::from(0x0000);
    /// Fill of Level-1 instruction cache.
    pub const L1I_CACHE_REFILL: Self = Self::from(0x0001);
    /// Level-1 instruction TLB fill.
    pub const L1I_TLB_REFILL: Self = Self::from(0x0002);
    /// Level-1 data cache fill.
    pub const L1D_CACHE_REFILL: Self = Self::from(0x0003);
    /// Level-1 data cache access.
    pub const L1D_CACHE: Self = Self::from(0x0004);
    /// Level-1 data TLB fill.
    pub const L1D_TLB_REFILL: Self = Self::from(0x0005);
    /// Retired load instruction.
    pub const LD_RETIRED: Self = Self::from(0x0006);
    /// Retired store instruction.
    pub const ST_RETIRED: Self = Self::from(0x0007);
    /// Retired instruction.
    pub const INST_RETIRED: Self = Self::from(0x0008);
    /// Enter exception.
    pub const EXC_TAKEN: Self = Self::from(0x0009);
    /// Return on exception.
    pub const EXC_RETURN: Self = Self::from(0x000a);
    /// Writing to the retired context identifier register.
    pub const CID_WRITE_RETIRED: Self = Self::from(0x000b);
    /// Retired program counter write.
    pub const PC_WRITE_RETIRED: Self = Self::from(0x000c);
    /// Retired immediate branch.
    pub const BR_IMMED_RETIRED: Self = Self::from(0x000d);
    /// The instruction returned by the retirement process.
    pub const BR_RETURN_RETIRED: Self = Self::from(0x000e);
    /// Retired misaligned load or store instructions.
    pub const UNALIGNED_LDST_RETIRED: Self = Self::from(0x000f);
    /// Mispredicted or unpredicted speculative branches.
    pub const BR_MIS_PRED: Self = Self::from(0x0010);
    /// Processor cycle, using a dedicated cycle counter.
    pub const CPU_CYCLES: Self = Self::from(0x0011);
    /// Predictable branches in speculative execution.
    pub const BR_PRED: Self = Self::from(0x0012);
    /// Data memory access.
    pub const MEM_ACCESS: Self = Self::from(0x0013);
    /// Level-1 instruction cache access.
    pub const L1I_CACHE: Self = Self::from(0x0014);
    /// Write-back of first-level data cache.
    pub const L1D_CACHE_WB: Self = Self::from(0x0015);
    /// Secondary data cache access.
    pub const L2D_CACHE: Self = Self::from(0x0016);
    /// Secondary data cache fill.
    pub const L2D_CACHE_REFILL: Self = Self::from(0x0017);
    /// Secondary data cache write-back.
    pub const L2D_CACHE_WB: Self = Self::from(0x0018);
    /// Bus access.
    pub const BUS_ACCESS: Self = Self::from(0x0019);
    /// Local memory error.
    pub const MEMORY_ERROR: Self = Self::from(0x001a);
    /// Speculative execution operations.
    pub const INST_SPEC: Self = Self::from(0x001b);
    /// Write to the retired translation table base register.
    pub const TTBR_WRITE_RETIRED: Self = Self::from(0x001c);
    /// Bus cycle.
    pub const BUS_CYCLES: Self = Self::from(0x001d);
    /// The previous counter overflow occurred. The kernel does not signal this event.
    pub const CHAIN: Self = Self::from(0x001e);
    /// Allocation without fill for Level 1 data cache.
    pub const L1D_CACHE_ALLOCATE: Self = Self::from(0x001f);
    /// Allocation without fill for Level-2 data cache.
    pub const L2D_CACHE_ALLOCATE: Self = Self::from(0x0020);
    /// Retired branch instruction.
    pub const BR_RETIRED: Self = Self::from(0x0021);
    /// Retired and predicted-failure branch.
    pub const BR_MIS_PRED_RETIRED: Self = Self::from(0x0022);
    /// Pause cycle caused by frontend reasons.
    pub const STALL_FRONTEND: Self = Self::from(0x0023);
    /// Backend-caused emission stall cycle.
    pub const STALL_BACKEND: Self = Self::from(0x0024);
    /// Level-1 data TLB access.
    pub const L1D_TLB: Self = Self::from(0x0025);
    /// Level-1 instruction TLB access.
    pub const L1I_TLB: Self = Self::from(0x0026);
    /// Secondary instruction cache access.
    pub const L2I_CACHE: Self = Self::from(0x0027);
    /// L2 instruction cache refill.
    pub const L2I_CACHE_REFILL: Self = Self::from(0x0028);
    /// Three-level data cache does not require fill allocation.
    pub const L3D_CACHE_ALLOCATE: Self = Self::from(0x0029);
    /// Three-level data cache fill.
    pub const L3D_CACHE_REFILL: Self = Self::from(0x002a);
    /// Three-level data cache access.
    pub const L3D_CACHE: Self = Self::from(0x002b);
    /// Three-level data cache write-back.
    pub const L3D_CACHE_WB: Self = Self::from(0x002c);
    /// Secondary data TLB fill.
    pub const L2D_TLB_REFILL: Self = Self::from(0x002d);
    /// Secondary instruction TLB fill.
    pub const L2I_TLB_REFILL: Self = Self::from(0x002e);
    /// Secondary data TLB access.
    pub const L2D_TLB: Self = Self::from(0x002f);
    /// Second-level instruction TLB access.
    pub const L2I_TLB: Self = Self::from(0x0030);
    /// Access to another processor socket.
    pub const REMOTE_ACCESS: Self = Self::from(0x0031);
    /// LLC access.
    pub const LL_CACHE: Self = Self::from(0x0032);
    /// LLC miss.
    pub const LL_CACHE_MISS: Self = Self::from(0x0033);
    /// Data TLB access that triggers a page table walk.
    pub const DTLB_WALK: Self = Self::from(0x0034);
    /// Instruction TLB access that triggers a page table walk.
    pub const ITLB_WALK: Self = Self::from(0x0035);
    /// LLC read access.
    pub const LL_CACHE_RD: Self = Self::from(0x0036);
    /// Last-level cache read miss.
    pub const LL_CACHE_MISS_RD: Self = Self::from(0x0037);
    /// Read from memory on another processor socket.
    pub const REMOTE_ACCESS_RD: Self = Self::from(0x0038);
    /// Long-latency L1 data cache read miss.
    pub const L1D_CACHE_LMISS_RD: Self = Self::from(0x0039);
    /// Retired micro-operation.
    pub const OP_RETIRED: Self = Self::from(0x003a);
    /// Speculative execution micro-operations.
    pub const OP_SPEC: Self = Self::from(0x003b);
    /// Cycle with no operation fed into the execution stage.
    pub const STALL: Self = Self::from(0x003c);
    /// Execution slot idle due to backend stall.
    pub const STALL_SLOT_BACKEND: Self = Self::from(0x003d);
    /// Execution slot idle due to frontend stall.
    pub const STALL_SLOT_FRONTEND: Self = Self::from(0x003e);
    /// A idle execution slot.
    pub const STALL_SLOT: Self = Self::from(0x003f);

    // PMCEID extended events.
    /// Sampling budget for profiling.
    pub const SAMPLE_POP: Self = Self::from(0x4000);
    /// Sample collected by profiling.
    pub const SAMPLE_FEED: Self = Self::from(0x4001);
    /// Filtered statistical profiling samples.
    pub const SAMPLE_FILTRATE: Self = Self::from(0x4002);
    /// Statistical analysis of samples conflicting with previous samples.
    pub const SAMPLE_COLLISION: Self = Self::from(0x4003);
    /// Fixed-frequency periodic.
    pub const CNT_CYCLES: Self = Self::from(0x4004);
    /// Backend stall cycles caused by memory access.
    pub const STALL_BACKEND_MEM: Self = Self::from(0x4005);
    /// Long latency miss in Level 1 instruction cache.
    pub const L1I_CACHE_LMISS: Self = Self::from(0x4006);
    /// Secondary data cache has a long-latency read miss.
    pub const L2D_CACHE_LMISS_RD: Self = Self::from(0x4009);
    /// Secondary instruction cache miss with long latency.
    pub const L2I_CACHE_LMISS: Self = Self::from(0x400a);
    /// Three-level data cache long latency read miss.
    pub const L3D_CACHE_LMISS_RD: Self = Self::from(0x400b);
    /// Track buffer write pointer wraparound.
    pub const TRB_WRAP: Self = Self::from(0x400c);
    /// Track buffer trigger events.
    pub const TRB_TRIG: Self = Self::from(0x400e);
    /// Track unit external output 0.
    pub const TRCEXTOUT0: Self = Self::from(0x4010);
    /// Track unit external output 1.
    pub const TRCEXTOUT1: Self = Self::from(0x4011);
    /// Track unit external output 2.
    pub const TRCEXTOUT2: Self = Self::from(0x4012);
    /// Track unit external output 3.
    pub const TRCEXTOUT3: Self = Self::from(0x4013);
    /// Cross-trigger interface output 4.
    pub const CTI_TRIGOUT4: Self = Self::from(0x4018);
    /// Cross-trigger interface output 5.
    pub const CTI_TRIGOUT5: Self = Self::from(0x4019);
    /// Cross-trigger interface output 6.
    pub const CTI_TRIGOUT6: Self = Self::from(0x401a);
    /// Cross-trigger interface output 7.
    pub const CTI_TRIGOUT7: Self = Self::from(0x401b);
    /// Memory access latency due to misalignment.
    pub const LDST_ALIGN_LAT: Self = Self::from(0x4020);
    /// Load latency due to misalignment.
    pub const LD_ALIGN_LAT: Self = Self::from(0x4021);
    /// Memory access latency due to misalignment.
    pub const ST_ALIGN_LAT: Self = Self::from(0x4022);
    /// Data access performing memory tag checking.
    pub const MEM_ACCESS_CHECKED: Self = Self::from(0x4024);
    /// Data read access performing memory tag checking.
    pub const MEM_ACCESS_CHECKED_RD: Self = Self::from(0x4025);
    /// Data write access performing memory tag checking.
    pub const MEM_ACCESS_CHECKED_WR: Self = Self::from(0x4026);

    /// Query the event bitmap from the boot information of this core.
    ///
    /// `None` indicates the index is out of range for the bitmap. Compatibility depends on the
    /// actual CPU and must be verified in the CPU manual.
    #[inline]
    pub const fn bitmap_support(self, events: &[u64; 2]) -> Option<bool> {
        match self.value() {
            code @ 0x0000..=0x003f => Some(events[0] & (1 << code) != 0),
            code @ 0x4000..=0x403f => Some(events[1] & (1 << (code - 0x4000)) != 0),
            _ => None,
        }
    }
}

/// Select the range when configuring performance counters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PmuScope {
    /// Specify thread execution at EL0.
    Thread(Cap<Tcb>),
    /// Execution in EL0 and EL1 for this core, including thread switching and kernel idle paths.
    Core,
}

/// Cumulative count for a single event. `Read` returns in configured order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PmuCount {
    /// Event ID.
    pub event: PmuEvent,
    /// A value accumulated since the last boot, held constant at that value
    /// once it reaches `u64::MAX`.
    pub count: u64,
}

repr_enum! {
    /// Methods of [`PmuControl`](crate::PmuControl).
    pub enum PmuControlOp: u64, start = 1, step = 1 {
        /// Set the measurement range and event group requires control of the capability and write
        /// permission to the target context.
        /// Capability 0 is attached to the target context. The core count carries only one
        /// capability, while the thread count uses capability 1 to specify the TCB. Each thread is
        /// associated with at most one context.
        /// MR0 is the number of events. MR1 and onward are unique event identifiers.
        /// Counting can be reconfigured after stopping. The event count must be between 1 and the
        /// capacity allocated by Retype. Values outside this range return a `RangeError`. The event
        /// group must also satisfy the core's programmable counter count limit.
        /// Event ID must be writable into the hardware selection field. Reject events for which the
        /// generic event bitmap is not advertised, and `SW_INCR` and `CHAIN`.
        /// For bitmap indices outside the bitmap range, the caller must verify actual CPU support
        /// and interpret the results.
        /// Clear the counter on success, retain the previous range, event, and counter on failure.
        /// This core returns `IllegalOperation` when PMU is not enabled.
        Configure,
    }
}

repr_enum! {
    /// Methods of [`PmuContext`](crate::PmuContext). The context becomes available after being
    /// configured by `PmuControl`.
    pub enum PmuContextOp: u64, start = 1, step = 1 {
        /// Start the entire counter from zero requires Write permission.
        /// Per-core counting exclusively uses this core's PMU, and is mutually exclusive with any
        /// already-launched thread counter.
        /// In thread mode, the target TCB must still exist.
        Start,
        /// Stop counting and retain the accumulated value, requires Write permission. Repeated
        /// stops maintain the same value.
        Stop,
        /// Read count requires Read permission. MR0 specifies the receive buffer size. On success,
        /// MR0 is updated with the number of events.
        /// Each entry in the IPC buffer's msg occupies two words, sequentially containing the event
        /// number and the cumulative value.
        /// Returns an error when capacity is insufficient, buffer remains unchanged. Core counter
        /// briefly stops during snapshot acquisition.
        /// After the TCB is destroyed, previously accumulated values may still be read.
        Read,
    }
}

impl PmuContextOp {
    /// A context may use up to 31 programmable counters and one dedicated cycle counter.
    pub const MAX_COUNTERS: usize = 32;
}
