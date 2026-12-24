// SPDX-License-Identifier: Apache-2.0
//! Boot information passed to this core by the loader.

use core::sync::atomic::{AtomicU32, Ordering};
use core::{fmt, result};

use moa_elf::SegmentFlags;
use moa_types::newtype;
use moa_uapi::{BootTable, PhysAddr, PhysRange};

use crate::{BootIts, BootLpis};

/// The physical location of the loaded image, target virtual address, and size.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct ImageRegion {
    /// Physical start address after loading.
    pub paddr: PhysAddr,
    /// The virtual start address within the user address space.
    pub vaddr: u64,
    /// Number of bytes in the region.
    pub len: u64,
}

/// The initial stack for the first user task is allocated and mapped to a
/// physical page by the kernel.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct RootTaskStack {
    /// Minimum virtual address of user stack, inclusive.
    pub base: u64,
    /// Exclusive upper bound of user stack region. The kernel places root task startup information
    /// below this address.
    pub top: u64,
    /// ELF's `PT_GNU_STACK.p_flags`.
    pub flags: SegmentFlags,
}

/// The load segment and initial stack layout for the first user task.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct RootTaskImage {
    /// User-mode virtual entry address.
    pub entry: u64,
    /// A region mapped with readable and executable permissions.
    pub text: ImageRegion,
    /// A region mapped with read-only permission, containing read-only data required by
    /// the user runtime library.
    pub rodata: ImageRegion,
    /// Readable and writable segments initialized by ELF files.
    pub data: ImageRegion,
    /// The tail of the readable-writeable segment, zeroed by the loader, is
    /// mapped together with `data`.
    pub bss: ImageRegion,
    /// ELF-declared user stack virtual range and permissions.
    pub stack: RootTaskStack,
}

newtype! {
    /// Handoff status word shared by the loader and kernel.
    pub struct KernelBootStatus(u32);
}

impl KernelBootStatus {
    /// The kernel has acknowledged the handoff.
    pub const ACK: Self = Self::from(0);
    /// The context's identifier does not match [`BootInfo::MAGIC`].
    pub const INVALID_BOOTINFO_MAGIC: Self = Self::from(1);
    /// The virtual address or length of the boot information does not match
    /// the kernel entry mapping.
    pub const INVALID_BOOTINFO_LAYOUT: Self = Self::from(2);
    /// This core's system counter frequency does not match the kernel configuration.
    pub const COUNTER_FREQUENCY_MISMATCH: Self = Self::from(3);
    /// Firmware version query failed, or PSCI version is below 0.2.
    pub const UNSUPPORTED_PSCI_VERSION: Self = Self::from(4);
    /// The suspend state encoding for the board does not match the format supported by firmware.
    pub const INVALID_SUSPEND_STATE: Self = Self::from(5);
    /// This core's hardware capabilities do not meet the requirements of the kernel image.
    pub const CPU_CAP_MISMATCH: Self = Self::from(6);
    /// The number of scheduling domains for this core exceeds supported range.
    pub const INVALID_DOMAIN_COUNT: Self = Self::from(7);
    /// Interrupt ranges, SPI ownership or GIC boot data violate the handoff protocol.
    pub const INVALID_IRQ_CONFIG: Self = Self::from(8);
    /// The core cannot register startup memory, retain the in-use range, or establish and restore
    /// kernel page tables.
    pub const MEMBLOCK_FAILED: Self = Self::from(9);
    /// The loader has received ACK and ends access to this core's startup information.
    pub const RELEASED: Self = Self::from(u32::MAX - 1);
    /// Waiting for the kernel to respond.
    pub const PENDING: Self = Self::from(u32::MAX);
}

impl fmt::Display for KernelBootStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::ACK => f.write_str("ACK"),
            Self::INVALID_BOOTINFO_MAGIC => f.write_str("invalid BootInfo magic"),
            Self::INVALID_BOOTINFO_LAYOUT => f.write_str("invalid BootInfo layout"),
            Self::COUNTER_FREQUENCY_MISMATCH => f.write_str("counter frequency mismatch"),
            Self::UNSUPPORTED_PSCI_VERSION => f.write_str("unsupported PSCI version"),
            Self::INVALID_SUSPEND_STATE => f.write_str("invalid suspend state"),
            Self::CPU_CAP_MISMATCH => f.write_str("CPU capability mismatch"),
            Self::INVALID_DOMAIN_COUNT => f.write_str("invalid scheduling domain count"),
            Self::INVALID_IRQ_CONFIG => f.write_str("invalid interrupt configuration"),
            Self::MEMBLOCK_FAILED => f.write_str("boot memory setup failed"),
            Self::RELEASED => f.write_str("Released"),
            Self::PENDING => f.write_str("Pending"),
            code => write!(f, "error {}", code.value()),
        }
    }
}

/// An error encoded as a kernel boot status.
pub type Result<T> = result::Result<T, KernelBootStatus>;

/// The loader writes CPU topology information by logical core number into the corresponding
/// capability contexts.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct BootCpu {
    /// The MPIDR affinity of the target core, preserving the bit position in the register.
    pub affinity: u64,
    /// Physical address of the target kernel's resident PSCI resume entry point.
    pub resume: PhysAddr,
}

/// The loader passes context-specific startup information to the kernel via `x0`.
///
/// `x0` carries the virtual address of a structure within the kernel `TTBR1` entry mapping. The
/// fixed header and trailing table are stored within the same contiguous region. Each table must
/// fit between the end of the fixed header and this core's `TTBR0` root table. The kernel first
/// verifies [`Self::magic`] and [`Self::byte_len`], then reads each table.
#[derive(Debug)]
#[repr(C)]
pub struct BootInfo {
    /// Fixed value [`Self::MAGIC`].
    pub magic: u64,
    /// The number of bytes from the `BootInfo` start to the kernel's physical load base. Cover the
    /// header, trailing table, temporary page table, and alignment padding between these regions.
    pub byte_len: u32,
    /// The logical index in the board-type CPU mapping table.
    pub cpuid: u32,

    /// Physical address of the PGD for the identity mapping of this core's private RAM, immediately
    /// followed by the PUD pages. After the core takes over the high-address stack and exception
    /// vectors, it writes this address to `TTBR0_EL1`.
    pub idmap_pgd: PhysAddr,
    /// The actual physical address corresponding to the kernel link base address `__kernel_start`.
    /// All kernel `PT_LOAD` segments use the same virtual-to-physical offset.
    pub kernel_phys_base: PhysAddr,
    /// The loader initializes secondary cores to [`KernelBootStatus::PENDING`] and stores
    /// [`KernelBootStatus::RELEASED`] after ACK. For the primary core, it sets `RELEASED` directly
    /// at handoff. The fixed header and this field's writable mapping must remain valid
    /// independently of the `magic` value.
    pub kernel_status: AtomicU32,
    /// The number of scheduling domains exposed by this core is at least one and at most
    /// [`Self::MAX_DOMAINS`].
    pub domain_count: u32,
    /// Number of ordinary INTIDs read from the distributor by the loader.
    pub irq_count: u32,

    /// The first user task loaded into this core's private RAM.
    pub root_task: RootTaskImage,
    /// Byte range of the application package. Empty when no package is present.
    pub app_package: PhysRange,

    /// A [`BootCpu`] table indexed by logical CPU ID, with this core holding a dedicated copy.
    pub cpus: BootTable,
    /// The board assigns a complete private RAM region table to this core, with
    /// elements of [`PhysRange`].
    pub private_ram: BootTable,
    /// Complete table of shared RAM ranges common to all kernels, with
    /// entries of type [`PhysRange`].
    pub shared_ram: BootTable,
    /// The board assigns a table of MMIO ranges to this core, with elements of [`PhysRange`].
    pub devices: BootTable,
    /// This core is assigned a SPI hardware INTID table, where each element is of type `u16`.
    /// Each 8-byte entry stores four INTID. Unused slots in the last group are padded with zeros.
    /// Number of entries records the actual number of allocated INTID values.
    pub spi_intids: BootTable,
    /// The interrupt controller's startup data, `count` is the number of bytes, formatted according
    /// to the board's interrupt controller.
    /// Handover format see [`IrqchipConfig`](crate::IrqchipConfig).
    pub irqchip_data: BootTable,
    /// A contiguous range of LPI INTID assignments for this core.
    pub lpi_intids: BootLpis,
}

impl BootInfo {
    /// Fixed identifier for boot information, represented in little-endian as `MOABOOT\0`.
    pub const MAGIC: u64 = u64::from_le_bytes(*b"MOABOOT\0");

    /// Maximum number of scheduling domains per kernel instance.
    pub const MAX_DOMAINS: u32 = 16;

    /// Validate the number of scheduling domains made available to this core.
    ///
    /// # Errors
    ///
    /// Returns an invalid domain count error if the number is zero or exceeds
    /// [`Self::MAX_DOMAINS`].
    #[inline]
    pub const fn validate_domain_count(count: u32) -> Result<()> {
        if count > 0 && count <= Self::MAX_DOMAINS {
            Ok(())
        } else {
            Err(KernelBootStatus::INVALID_DOMAIN_COUNT)
        }
    }

    /// The kernel publishes status with `Release` ordering when handoff completes or boot fails.
    pub fn report_kernel_status(&self, status: KernelBootStatus) {
        self.kernel_status.store(status.value(), Ordering::Release);
    }

    /// CPU topology ordered by logical core number.
    ///
    /// # Safety
    ///
    /// The startup block must conform to the handoff protocol, and the trailing table must remain
    /// valid and read-only during borrowing.
    #[inline(always)]
    pub unsafe fn cpus(&self) -> &[BootCpu] {
        // SAFETY: The handoff protocol specifies that the elements of this table are BootCpu.
        unsafe { self.cpus.as_slice(self) }
    }

    /// This core's private RAM region.
    ///
    /// # Safety
    ///
    /// The startup block must conform to the handoff protocol, and the trailing table must remain
    /// valid and read-only during borrowing.
    #[inline(always)]
    pub unsafe fn private_ram(&self) -> &[PhysRange] {
        // SAFETY: The handoff protocol specifies that the elements of this table are PhysRange.
        unsafe { self.private_ram.as_slice(self) }
    }

    /// Shared RAM ranges common to all kernels.
    ///
    /// # Safety
    ///
    /// The startup block must conform to the handoff protocol, and the trailing table must remain
    /// valid and read-only during borrowing.
    #[inline(always)]
    pub unsafe fn shared_ram(&self) -> &[PhysRange] {
        // SAFETY: The handoff protocol specifies that the elements of this table are PhysRange.
        unsafe { self.shared_ram.as_slice(self) }
    }

    /// This core's available device MMIO regions.
    ///
    /// # Safety
    ///
    /// The startup block must conform to the handoff protocol, and the trailing table must remain
    /// valid and read-only during borrowing.
    #[inline(always)]
    pub unsafe fn devices(&self) -> &[PhysRange] {
        // SAFETY: The handoff protocol specifies that the elements of this table are PhysRange.
        unsafe { self.devices.as_slice(self) }
    }

    /// This core's assignable SPI INTID.
    ///
    /// # Safety
    ///
    /// The startup block must conform to the handoff protocol, and the trailing table must remain
    /// valid and read-only during borrowing.
    #[inline(always)]
    pub unsafe fn spi_intids(&self) -> &[u16] {
        // SAFETY: The handoff protocol specifies that the elements of this table are u16.
        unsafe { self.spi_intids.as_slice(self) }
    }

    /// Interrupt controller's private data passed during loader handoff.
    ///
    /// # Safety
    ///
    /// The startup block must conform to the handoff protocol, and the trailing table must remain
    /// valid and read-only during borrowing.
    #[inline(always)]
    pub unsafe fn irqchip_data(&self) -> &[u8] {
        // SAFETY: The handoff protocol specifies that this table is read byte-by-byte.
        unsafe { self.irqchip_data.as_slice(self) }
    }

    /// Borrow the ITS recovery table.
    ///
    /// # Safety
    ///
    /// `irqchip_data` must conform to the `GICv3` trailing table layout and is valid and read-only
    /// during borrowing.
    #[inline(always)]
    pub unsafe fn its(&self) -> &[BootIts] {
        if self.irqchip_data.count == 0 {
            return &[];
        }
        let table = BootTable {
            offset: self.irqchip_data.offset,
            count: self.irqchip_data.count / BootIts::BYTES,
        };
        // SAFETY: The caller guarantees the layout and lifetime of the ITS trailing table.
        unsafe { table.as_slice(self) }
    }
}
