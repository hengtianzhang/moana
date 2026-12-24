// SPDX-License-Identifier: Apache-2.0
//! Capabilities and boot-time information for the initial root task.
//!
//! The root task, at its EL0 entry point, has `x0` and the initial `SP` both pointing to
//! [`RootBootInfo`]. Boot information and trailing table are adjacent to the stack region's upper
//! bound. The IPC buffer is located in a separately mapped readable and writable page. The user
//! address is provided by [`RootBootInfo::ipc_buffer`], with the corresponding capability being
//! [`InitialCap::IpcBufferFrame`]. The image, stack, and lower-level page table capabilities are
//! directly installed into the root `CNode`. The slot range is provided by the boot information.
//!
//! ## `AArch64` startup stack layout
//!
//! The fixed addresses in the diagram are taken from the default user linking layout. Offsets with
//! `+` are relative to entry `x0`. `N` is the number of entries in [`RootBootInfo::memory`], and
//! `M` is the number of entries in [`RootBootInfo::spi_intids`].
//!
//! ```text
//! Low addresses
//! 0x0000_ffff_ffff_c000  +--------------------------------------+  stack_base
//!                        | Stack grows toward lower addresses   |
//!                        +--------------------------------------+  +0x00 (x0 = initial SP)
//!                        | RootBootInfo header (184 B)          |
//!                        |   +0x00 cpuid, +0x04 cnode_radix     |
//!                        |   +0x08 first_free_slot              |
//!                        |   +0x10 ipc_buffer                   |
//!                        |   +0x18 stack_base                   |
//!                        |   +0x20 memory (offset, count)       |
//!                        |   +0x28 spi_intids (offset, count)   |
//!                        |   +0x30 cpu_count                    |
//!                        |   +0x38 app_package (start, end)     |
//!                        |   +0x48 dma_cache_alignment          |
//!                        |   +0x50 hwcap (3 x u64)              |
//!                        |   +0x68 image_frames (start, end)    |
//!                        |   +0x78 stack_frames (start, end)    |
//!                        |   +0x88 page_tables (start, end)     |
//!                        |   +0x98 domain_count                 |
//!                        |   +0x9c padding (4 B)                |
//!                        |   +0xa0 pmu_events (2 x u64)         |
//!                        |   +0xb0 lpi_intids (base, count)     |
//!                        +--------------------------------------+  memory.offset
//!                        | BootMemory[N] (32 B per entry)       |
//!                        +--------------------------------------+  memory.offset + 32*N
//!                        | Alignment padding (0–14 B)           |
//!                        +--------------------------------------+  spi_intids.offset
//!                        | SPI INTID[M] (u16, 2 B per entry)    |
//! 0x0001_0000_0000_0000  +--------------------------------------+  exclusive stack end
//! High addresses
//! ```
//!
//! The kernel calculates the initial SP by subtracting the length of the boot information block
//! from the upper bound of the stack region, then aligning downward to 16 bytes.
//! Padding due to alignment occurs before the SPI table. The entire boot information block resides
//! within the highest 4 KiB page of the stack, with the default layout placing the start of that
//! page at `0x0000_ffff_ffff_f000`.
//! The default stack spans 16 KiB. The root task can use the bytes from the stack base up to
//! the initial SP.

use core::{ptr, slice};

use moa_types::repr_enum;

use crate::{HwCap, IpcBuffer, PhysAddr, PmuEvent};

repr_enum! {
    /// Root task's fixed capability slot in the initial `CSpace`.
    ///
    /// Slot zero is left empty, and capability address is resolved according to the full root depth
    /// in the boot information.
    pub enum InitialCap: u64, start = 1, step = 1 {
        /// Root `CNode`.
        RootCNode,
        /// Root task thread.
        RootTcb,
        /// Root task address space.
        RootVSpace,
        /// Root task scheduling context.
        RootSchedContext,
        /// This core's scheduling control.
        SchedControl,
        /// Interrupt control.
        IrqControl,
        /// ASID control.
        AsidControl,
        /// Initial ASID pool.
        AsidPool,
        /// Scheduling domain control.
        DomainControl,
        /// Each root task holds four full-privilege power management capabilities.
        PowerControl,
        /// The 4 KiB frame housing the root task's IPC buffer is mapped into the root address
        /// space.
        /// Buffer page occupancy: first 1 KiB, the remaining 3 KiB managed by root task.
        IpcBufferFrame,
        /// FP/SIMD context initially bound to the root task.
        RootFpContext,
        /// This core PMU configuration privilege. Enable state can be determined by the
        /// `CPU_CYCLES` event bit in the boot information.
        PmuControl,
    }
}

/// Tables stored consecutively within the boot information block must be aligned to the boundary
/// specified by their table type.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct BootTable {
    /// Byte offset from the start of the boot information block.
    pub offset: u32,
    /// Number of entries.
    pub count: u32,
}

impl BootTable {
    /// Borrow the tailchain from the address of the boot information header.
    ///
    /// # Safety
    ///
    /// The offset relative to `header` must be computable to determine the table start, and there
    /// must be an exposed pointer source covering the table.
    /// The start and entry must satisfy the requirements of [`slice::from_raw_parts`], and the
    /// slice must remain valid and read-only during the borrow.
    #[inline(always)]
    pub unsafe fn as_slice<'a, T>(&self, header: &'a impl Sized) -> &'a [T] {
        let address = ptr::from_ref(header).addr() + self.offset as usize;
        // SAFETY: The caller guarantees that the address range and table entries are accessible for
        // shared read access via T.
        unsafe { slice::from_raw_parts(ptr::with_exposed_provenance(address), self.count as usize) }
    }
}

/// A contiguous range of startup capability slots within the root `CNode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct BootSlots {
    /// First capability address.
    pub start: u64,
    /// Exclusive endpoint.
    pub end: u64,
}

/// A physical address range with an inclusive start and exclusive end.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(C)]
pub struct PhysRange {
    /// Starting physical address, inclusive.
    pub start: PhysAddr,
    /// Exclusive end address.
    pub end: PhysAddr,
}

impl PhysRange {
    /// Construct a left-closed, right-open interval from start and end physical addresses.
    pub const fn new(start: u64, end: u64) -> Self {
        Self { start: PhysAddr::from(start), end: PhysAddr::from(end) }
    }

    /// Construct a left-closed, right-open interval from a starting physical
    /// address and number of bytes.
    ///
    /// # Panics
    ///
    /// Exclusivity endpoint triggered when exclusive endpoint exceeds `u64`.
    pub const fn from(start: PhysAddr, size: u64) -> Self {
        Self::new(start.value(), start.value().strict_add(size))
    }

    /// When the endpoint is less than or equal to the start point, the interval is empty.
    pub const fn is_empty(&self) -> bool {
        self.end.value() <= self.start.value()
    }
}

repr_enum! {
    /// Root task can have typeable physical memory. Shared RAM and devices can only produce Frame
    /// or untyped sub-Untyped.
    pub enum BootMemoryKind: u64 {
        /// This core has exclusive access to regular physical memory.
        Private = 0,
        /// Normal memory shared between kernels. Existing contents are preserved.
        Shared = 1,
        /// Device registers.
        Device = 2,
    }
}

/// A continuous physical address range and an initial untyped capability covering the entire range.
/// Large intervals exceeding the precise length encoding limit can be split into multiple entries.
#[derive(Debug, Clone, Copy)]
#[repr(C)]
pub struct BootMemory {
    /// Physical address range aligned to page boundaries on both ends.
    pub range: PhysRange,
    /// Cover the untyped capability address within this interval.
    pub slot: u64,
    /// Types of objects that can be created and their physical memory attributes.
    pub kind: BootMemoryKind,
}

/// This core's available contiguous LPI INTID range.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct BootLpis {
    /// First LPI. Valid only when `count` is non-zero.
    pub base: u32,
    /// Number of LPIs for this core.
    pub count: u32,
}

/// The first user task on each core receives startup information in x0. All trailing table offsets
/// are relative to the start of this header.
#[repr(C)]
#[derive(Debug)]
pub struct RootBootInfo {
    /// The logical core number of the CPU hosting the root task.
    pub cpuid: u32,
    /// Bit width of slot index for root `CNode`. Uses full 64-bit capability address.
    pub cnode_radix: u32,
    /// The root task's allocated slot range at startup is `first_free_slot..(1 << cnode_radix)`.
    pub first_free_slot: u64,
    /// User address of bound IPC buffer.
    pub ipc_buffer: *mut IpcBuffer,
    /// The root task's initial stack is mapped at the lowest user virtual address, with the stack
    /// growing toward lower addresses.
    pub stack_base: u64,
    /// Memory interval table for the root task, with table entries of type [`BootMemory`].
    pub memory: BootTable,
    /// This core's available SPI INTID table consists of entries of type `u16`.
    pub spi_intids: BootTable,
    /// Number of kernel instances started, used to construct IPI target masks.
    pub cpu_count: u64,
    /// Physical address range of the shared application package.
    pub app_package: PhysRange,
    /// DMA buffer start and reserved length cache isolation alignment, in bytes. Zero indicates no
    /// additional alignment required.
    pub dma_cache_alignment: usize,
    /// The core advertises hardware capabilities to EL0 via `HWCAP`, `HWCAP2`, and `HWCAP3`.
    /// Threads using FP or ASIMD must bind to a floating-point context. The root
    /// thread is bound at startup.
    pub hwcap: [u64; HwCap::WORDS],
    /// Mapped Frame capabilities of the root task image, ordered by virtual address.
    pub image_frames: BootSlots,
    /// Mapped stack page frame capabilities, arranged by virtual address starting from
    /// `stack_base`.
    /// The last slot corresponds to the top page of the stack containing this boot information.
    pub stack_frames: BootSlots,
    /// A lower-level `PageTable` capability within the user address space. Ordered by the starting
    /// virtual address they cover, parent tables appear before child tables at the same address.
    pub page_tables: BootSlots,
    /// The number of schedulable domains opened by this core, with domain indices starting from
    /// zero. The root thread initially resides in domain 0.
    pub domain_count: u32,
    /// This core features a configurable general-purpose PMU event. The two sets of events are
    /// numbered bit-wise starting from offsets `0x0000` and `0x4000`, respectively. Both fields are
    /// zero when PMU is disabled. When enabled, always advertise the dedicated
    /// counter for `CPU_CYCLES`.
    pub pmu_events: [u64; 2],
    /// This core's available LPI INTID range.
    pub lpi_intids: BootLpis,
}

impl RootBootInfo {
    /// Memory region of the root task and the corresponding untyped capability.
    ///
    /// # Safety
    ///
    /// The startup block must conform to the handoff protocol, and the trailing table must remain
    /// valid and read-only during borrowing.
    #[inline(always)]
    pub unsafe fn memory(&self) -> &[BootMemory] {
        // SAFETY: Root task startup protocol specifies that entries in this table are BootMemory.
        unsafe { self.memory.as_slice(self) }
    }

    /// This core's assignable SPI INTID.
    ///
    /// # Safety
    ///
    /// The startup block must conform to the handoff protocol, and the trailing table must remain
    /// valid and read-only during borrowing.
    #[inline(always)]
    pub unsafe fn spi_intids(&self) -> &[u16] {
        // SAFETY: The root task startup protocol specifies that the elements of this table are u16.
        unsafe { self.spi_intids.as_slice(self) }
    }

    /// Does this core provide the specified hardware capability to user programs?
    #[inline]
    pub const fn has_hwcap(&self, cap: HwCap) -> bool {
        self.hwcap[cap.word_index()] & cap.word_mask() != 0
    }

    /// Does this core's event bitmap advertise the specified events?
    ///
    /// Returns `false` for indices outside the bitmap range, with support details provided by the
    /// actual CPU manual.
    #[inline]
    pub const fn has_pmu_event(&self, event: PmuEvent) -> bool {
        matches!(event.bitmap_support(&self.pmu_events), Some(true))
    }
}
