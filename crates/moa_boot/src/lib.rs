// SPDX-License-Identifier: Apache-2.0
//! Boot types shared by the board tools, loader and kernel.
//!
//! # Loader-to-kernel handoff
//!
//! ## Memory ownership
//!
//! The boot core's private RAM holds the loader image `[_head, _end)` and its page tables. The
//! image includes code, data, embedded packages, boot stacks, the PGD and BSS. Keep the kernel,
//! root task, `BootInfo` and all data needed after handoff clear of both the
//! image and the page tables.
//!
//! Shared RAM is separate from every core's private RAM. The loader passes the board's private RAM,
//! shared RAM and device MMIO ranges through unchanged. Each core keeps its own copy of the
//! trailing [CPU table](BootInfo::cpus) in private RAM, indexed by logical CPU ID.
//!
//! ## Interrupts
//!
//! The loader sets SPI routes and trigger modes and leaves all SPIs disabled.
//! [`BootInfo::irq_count`] gives the hardware count of regular INTIDs. The kernel must restrict
//! `IrqControl` to the SPIs assigned to this core in [`BootInfo::spi_intids`].
//!
//! [`GicV3Config`] describes the redistributor range. The loader assigns each core a range of LPI
//! INTIDs unique across the board and records it in [`BootInfo::lpi_intids`]. ITS tables occupy
//! dedicated RAM for the lifetime of the system. [`IrqchipConfig`] defines the layout of
//! [`BootInfo::irqchip_data`].
//!
//! ## Private RAM layout
//!
//! Place the root task at the top of private RAM, rounding its end down to 4 KiB. Subtract the
//! page-aligned kernel image size from the root task's base, then round down to 2 MiB to get the
//! kernel load address. The gap between the images is less than 2 MiB, so at most 2 MiB minus 4 KiB
//! is available as whole pages.
//!
//! The kernel starts with `.init.*`, followed by the resident segments. The upper end of the
//! preceding 32 MiB holds `BootInfo`, its trailing tables and the temporary page tables, in that
//! order. [`BootInfo::byte_len`] spans the interval from the start of `BootInfo`
//! to the kernel load address.
//!
//! For contiguous private RAM, the diagram pairs physical addresses on the left with temporary
//! `TTBR1` virtual addresses on the right.
//!
//! ```text
//! Low addresses
//! 4 GiB - 30 MiB  0x0_fe20_0000  +--------------------------------+  0xffff_0000_0000_0000
//!                                | Space before BootInfo          |
//!                                +--------------------------------+
//!                                | BootInfo header                |
//!                                +--------------------------------+
//!                                | Padding 0 (0 bytes)            |
//!                                +--------------------------------+
//!                                | Trailing tables                |
//!                                +--------------------------------+
//!                                | Padding 1 (0 bytes)            |
//!                                +--------------------------------+
//!                                | TTBR0 PGD                      |
//!                                | TTBR0 PUD x N                  |
//!                                +--------------------------------+
//!                                | TTBR1 PGD                      |
//!                                | TTBR1 PUD x P                  |
//!                                | TTBR1 PMD x M                  |
//!                                +--------------------------------+
//!                                | Padding 2 (0 bytes)            |
//! 4 GiB + 2 MiB   0x1_0020_0000  +--------------------------------+  0xffff_0000_0200_0000
//!                                | Kernel .init.*                 |
//!                                | Kernel resident segments       |
//!                                +--------------------------------+
//!                                | Padding 3 (< 2 MiB)            |
//!                                +--------------------------------+
//!                                | root task                      |
//!                                +--------------------------------+
//!                                | Padding 4 (< 4 KiB)            |
//! Top of this CPU's private RAM  +--------------------------------+
//! High addresses
//! ```
//!
//! Work backwards from the start of the `TTBR0` tables to place `BootInfo`. Respect each type's
//! alignment and pad the ends of the SPI table and interrupt controller data to 8 bytes.
//!
//! ## Kernel entry mapping
//!
//! Each core maps its 2 MiB-aligned physical window at [`KERNEL_WINDOW_BASE`] in `TTBR1`. Physical
//! and virtual offsets within the window match. The kernel loads at the physical window base plus
//! [`KERNEL_OFFSET`] and links at [`KERNEL_LINK_BASE`] on every core.
//!
//! On entry, `x0` holds the virtual address of `BootInfo`, equal to [`KERNEL_LINK_BASE`] minus
//! [`BootInfo::byte_len`].
//!
//! Map continuously in 2 MiB chunks from the mapping start, covering all kernel `PT_LOAD` segments
//! (including `.init.*`) and the entire `BootInfo`.
//! Each block within the high-address window must be entirely contained within this core's private
//! RAM, and the block covering `BootInfo` must be writable.
//! The last 2 MiB block may also map some or all of the initial user task's physical pages.
//! The user-mode mapping for the first user task is established by the kernel based on
//! [`BootInfo::root_task`].
//! [`RootTaskImage::stack`] describes the virtual address range and permissions of the user stack.
//! The kernel allocates physical pages for this range.
//!
//! The `TTBR1` tables immediately precede the kernel load base. In order, they occupy one PGD page,
//! P PUD pages and M PMD pages.
//! Divide the entry mapping size in bytes by 512 GiB for P and by 1 GiB for M, rounding each result
//! up.
//! Both sets of page tables and `BootInfo` together must fit in the 32 MiB prefix.
//! The `TTBR0` tables extend from [`BootInfo::idmap_pgd`] to the start of the `TTBR1` PGD. They
//! occupy one PGD page plus one PUD page for each 512 GiB window intersecting this core's private
//! RAM.
//! The low identity mapping uses only 1 GiB PUD blocks. Round both ends of each private RAM region
//! outwards.
//! A block may also contain another core's RAM, shared RAM, devices or holes.
//! When accessing or allocating private RAM through this mapping, the kernel must respect the exact
//! bounds in [`BootInfo::private_ram`].
//!
//! On kernel entry, `TTBR0_EL1` still points to the loader's page tables. After taking over the
//! high-address stack and exception vectors, the kernel installs [`BootInfo::idmap_pgd`] in this
//! core's `TTBR0_EL1` and synchronizes the local TLB.
//! After installing its own `TTBR1` and returning to a high address, the kernel disables
//! low-address table walks and clears `TTBR0_EL1`.
//! Both sets of handoff tables can be reclaimed after the translation switch and local TLB
//! synchronization.
//! Power management uses the identity tables and resume context retained by each core.
//!
//! ## Per-core handoff and reclamation
//!
//! 1. Before releasing a secondary core, the primary core prepares its kernel image, initial user
//!    task, `BootInfo` and any page tables needed after handoff. The shared application package
//!    must be ready before the first secondary core starts.
//! 2. The loader initializes the secondary core's state to [`KernelBootStatus::PENDING`].
//!    Once the secondary core initializes its kernel page tables, runtime state, root task and
//!    required resume tables, it publishes [`KernelBootStatus::ACK`] via
//!    [`BootInfo::report_kernel_status`].
//!    The secondary core reports configuration, memory registration and page table setup errors
//!    through the same field.
//! 3. After reading ACK with `Acquire`, the primary core stores [`KernelBootStatus::RELEASED`] with
//!    `Release`, stops accessing the secondary core's boot block and releases the next secondary
//!    core.
//!    Once the secondary core observes this state with `Acquire`, the loader no longer holds its
//!    boot block.
//!    Both sides must access the status field with matching Normal memory and shareability
//!    attributes.
//!    An error code or timeout aborts the handoff. After all secondary cores acknowledge, the
//!    primary core enters the kernel with its own state initialized to `RELEASED`.
//! 4. The boot allocator must skip the kernel image, `BootInfo`, two handoff page tables, and the
//!    root task image.
//!    The physical starting point of the startup block equals [`BootInfo::kernel_phys_base`] minus
//!    [`BootInfo::byte_len`], with the header and tail tables terminating at
//!    [`BootInfo::idmap_pgd`].
//!    After boot allocation and the last read of boot information, the kernel releases the physical
//!    reservations for the boot block, handoff tables and initialization sections. It then grants
//!    Untyped capabilities to the root task, which can use them to allocate memory in user space.
//!    The complete page occupied by [`BootInfo::app_package`] must be retained.
//!    After the primary core completes stack, exception vector, and page table switching, it may
//!    reclaim the loader image and its page table pages.

#![no_std]
#![allow(internal_features)]
#![feature(const_heap, const_trait_impl, core_intrinsics)]

mod bootinfo;
mod config;
mod descriptor;
mod entry;
mod irqchip;
mod its;
mod layout;
mod mmio;
mod paging;
mod psci;

pub use bootinfo::{
    BootCpu, BootInfo, ImageRegion, KernelBootStatus, Result, RootTaskImage, RootTaskStack,
};
pub use config::{BootConfig, pa_range, validate_boot_config, validate_counter_frequency};
pub use descriptor::{
    DESC_AF, DESC_BLOCK, DESC_CONT, DESC_DEVICE_NGNRE, DESC_INNER_SHAREABLE, DESC_NORMAL,
    DESC_NORMAL_NC, DESC_PXN, DESC_TABLE, DESC_TYPE_MASK, DESC_UXN, DESC_VALID, MAIR_ATTR,
};
pub use entry::{CURRENT_EL_EL2, PSR_EL1H_MASKED, SCTLR_EL1_SPAN, SCTLR_EL2_INITIAL};
pub use irqchip::{
    FIRST_LPI, FIRST_PPI, FIRST_SPI, GicV2Config, GicV3Config, IrqchipConfig, LPI_INTID_LIMIT,
    MAX_GIC_IRQS,
};
pub use its::{
    BootIts, GICR_ENABLE_LPIS, GICR_PENDBASER, GICR_PENDBASER_PTZ, GICR_PROPBASER, GITS_BASER,
    GITS_BASER_COUNT, GITS_CBASER, GITS_CREADR, GITS_CTLR, GITS_CWRITER, GITS_ENABLE,
    GITS_IMMEDIATE_DISABLE, GITS_QUIESCENT, GITS_TABLE_VALID, GITS_TYPER, ItsCommand,
    its_hardware_collections,
};
pub use layout::{
    KERNEL_LINK_BASE, KERNEL_OFFSET, KERNEL_RESUME_FIELD, KERNEL_STACK_SIZE, KERNEL_WINDOW_BASE,
    LOADER_STACK_SIZE, ROOT_TASK_STACK_SIZE, USER_LINK_BASE, USER_STACK_TOP,
};
pub use mmio::{MmioRanges, const_mmio_table};
pub use moa_elf::SegmentFlags;
pub use moa_uapi::BootLpis;
pub use paging::{
    PAGE_SIZE, PGD_SIZE, PMD_CONT_SIZE, PMD_SIZE, PT_ENTRIES, PUD_SIZE, TCR_EPD0, TCR_EPD1,
};
pub use psci::{PSCI_0_2, PsciConduit, PsciFunction, SmcccWorkaround};
