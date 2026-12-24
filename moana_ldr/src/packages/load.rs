//! Plan and load the boot image, boot information, and entry page table for each core.

use core::mem::{align_of, size_of};
use core::sync::atomic::AtomicU32;
use core::{ptr, slice};

use moa_align::{align_down, align_up};
use moa_boot::{
    BootCpu, BootInfo, BootIts, ImageRegion, IrqchipConfig, KERNEL_LINK_BASE, KERNEL_OFFSET,
    KernelBootStatus, PAGE_SIZE, PMD_SIZE, PT_ENTRIES, RootTaskImage, RootTaskStack,
};
use moa_cpio::CpioArchive;
use moa_elf::{Elf64, SegmentFlags};
use moa_uapi::{BootTable, PhysAddr, PhysRange};

use super::{archive, image, memory};
use crate::arch::clean_kernel_code;
use crate::config::LoaderConfig;
use crate::drivers;
use crate::mmap::{
    Ttbr1Tables, count_pud_tables, phys_ranges, write_kernel_ttbr0, write_kernel_ttbr1,
};

const EMPTY_REGION: ImageRegion = ImageRegion { paddr: PhysAddr::from(0), vaddr: 0, len: 0 };

const INFO_HEADER_SIZE: usize = align_up(size_of::<BootInfo>(), align_of::<PhysRange>());

/// Grant a CPU the entry state assigned to that core.
#[derive(Clone, Copy, Debug)]
pub(crate) struct KernelLaunch {
    pub(crate) entry: u64,
    /// Virtual address of the boot information passed to the kernel entry.
    pub(crate) bootinfo: u64,
    pub(crate) pgd: PhysAddr,
}

#[derive(Debug)]
struct Layout {
    root: PhysRange,
    kernel: PhysRange,
    bootinfo: PhysRange,
    ttbr0: PhysRange,
    ttbr1: PhysRange,
    mapped: PhysRange,
}

impl Layout {
    fn place(root: PhysRange, kernel_len: u64, info_len: u64, ttbr0_pages: u64) -> Option<Self> {
        let kernel_len = align_up(kernel_len, PAGE_SIZE);
        let kernel_start = align_down(root.start.value().checked_sub(kernel_len)?, PMD_SIZE);
        let kernel_end = kernel_start + kernel_len;
        let mapped_start = kernel_start.checked_sub(KERNEL_OFFSET)?;
        let mapped_end = align_up(kernel_end, PMD_SIZE);
        let mapped = PhysRange::new(mapped_start, mapped_end);
        let ttbr1_pages = Ttbr1Tables::new(&mapped).pages() as u64;
        let ttbr1_start = kernel_start.checked_sub(ttbr1_pages * PAGE_SIZE)?;
        let ttbr0_start = ttbr1_start.checked_sub(ttbr0_pages * PAGE_SIZE)?;
        let info_start =
            align_down(ttbr0_start.checked_sub(info_len)?, align_of::<BootInfo>() as u64);
        if info_start < mapped_start {
            return None;
        }

        Some(Self {
            root,
            kernel: PhysRange::new(kernel_start, kernel_end),
            bootinfo: PhysRange::new(info_start, ttbr0_start),
            ttbr0: PhysRange::new(ttbr0_start, ttbr1_start),
            ttbr1: PhysRange::new(ttbr1_start, kernel_start),
            mapped,
        })
    }
}

#[derive(Debug)]
struct CpuImages<'a> {
    kernel: Elf64<'a>,
    root: Elf64<'a>,
    root_link_base: u64,
    root_stack: RootTaskStack,
    layout: Layout,
}

/// Boot package and already verified physical memory allocation conditions.
#[derive(Debug)]
pub(crate) struct PreparedPackages<'a> {
    kernel: CpioArchive<'a>,
    app_range: PhysRange,
    loader: &'a PhysRange,
    loader_tables: &'a PhysRange,
    cpus: &'a [BootCpu],
    remaining: PhysRange,
}

impl<'a> PreparedPackages<'a> {
    /// # Safety
    ///
    /// The private RAM containing the primary core's trailing tables must be exclusively writable.
    /// The primary core is handed off last.
    pub(super) unsafe fn new<C: LoaderConfig>(
        primary: usize,
        kernel: &'a [u8],
        app_range: &PhysRange,
        loader: &'a PhysRange,
        loader_tables: &'a PhysRange,
        remaining: &PhysRange,
    ) -> Self {
        let mut packages = Self {
            kernel: CpioArchive::new(kernel),
            app_range: *app_range,
            loader,
            loader_tables,
            cpus: &[],
            remaining: *remaining,
        };
        // The primary core goes last. Prepare the full topology in its trailing table,
        // then copy it to each core.
        let primary_images = packages.plan_cpu::<C>(primary);
        let dest = (primary_images.layout.bootinfo.start.value() + INFO_HEADER_SIZE as u64)
            as *mut BootCpu;
        for (cpuid, cpu) in C::CPU_MAP.iter().enumerate() {
            let images =
                if cpuid == primary { &primary_images } else { &packages.plan_cpu::<C>(cpuid) };
            let offset = image::resume_offset(&images.kernel);
            let entry = BootCpu {
                affinity: cpu.mpidr_affinity(),
                resume: PhysAddr::from(images.layout.kernel.start.value() + offset),
            };
            // SAFETY: The primary core's layout is valid. The first trailing table reserves space
            // for every logical core. No kernel has been released yet.
            unsafe { dest.add(cpuid).write(entry) };
        }
        // SAFETY: All entries are initialized. The primary core's trailing table remains read-only
        // until all handoffs finish.
        packages.cpus = unsafe { slice::from_raw_parts(dest, C::CPU_MAP.len()) };
        packages
    }

    /// Complete CPU loading and cache maintenance, return the physical address of the entry state
    /// and startup information.
    /// # Safety
    ///
    /// Only one instance of the logical CPU can be loaded at a time. During this period, the target
    /// core must remain in the loader's wait state.
    /// Static configuration must accurately describe the physical memory that is writable during
    /// this boot and its identity mapping.
    pub(crate) unsafe fn load_cpu<C: LoaderConfig>(
        &self,
        cpuid: usize,
        irq_count: u32,
        primary: bool,
    ) -> (KernelLaunch, PhysAddr) {
        let images = self.plan_cpu::<C>(cpuid);
        let kernel = &images.kernel;
        let layout = &images.layout;
        let cpu = &C::CPU_MAP[cpuid];
        let extra = self.extra_ram::<C>(cpuid);

        for segment in kernel.load_segments() {
            let paddr = layout.kernel.start.value() + (segment.vaddr() - KERNEL_LINK_BASE);
            // SAFETY: Each segment's physical address range lies within the current CPU's loaded
            // range, and segments do not overlap.
            unsafe { image::load_segment(&segment, paddr) };
            if segment.flags().contains(SegmentFlags::EXECUTE) {
                clean_kernel_code::<C>(&PhysRange::new(paddr, paddr + segment.memsz()));
            }
        }
        // SAFETY: The layout reserves two exclusive page tables within this core's RAM, verified
        // for capacity, alignment, and writable range.
        unsafe {
            write_kernel_ttbr0(layout.ttbr0.start, cpu.rams(), extra);
            write_kernel_ttbr1(layout.ttbr1.start, &layout.mapped);
        }

        let info = layout.bootinfo.start.value();
        let byte_len =
            u32::try_from(layout.kernel.start.value() - info).expect("BootInfo span length");
        let mut table_offset = INFO_HEADER_SIZE;
        // SAFETY: Reserves sufficient and aligned space for the header and trailer tables, target
        // core not yet authorized to read.
        unsafe {
            let cpus = BootTable {
                offset: u32::try_from(table_offset).unwrap(),
                count: u32::try_from(C::CPU_MAP.len()).unwrap(),
            };
            let dest = (info + u64::from(cpus.offset)) as *mut BootCpu;
            if !ptr::eq(self.cpus.as_ptr(), dest) {
                ptr::copy_nonoverlapping(self.cpus.as_ptr(), dest, self.cpus.len());
            }
            table_offset += size_of_val(self.cpus);
            let private_ram =
                write_table(info, &mut table_offset, cpu.rams().iter().chain(extra).copied());
            let shared_ram = write_table(info, &mut table_offset, C::SHARED_RAM.iter().copied());
            let devices = write_table(info, &mut table_offset, cpu.devices().iter().copied());
            let spi_intids =
                write_table(info, &mut table_offset, cpu.spis().iter().map(|spi| spi.intid));
            let irqchip_data = write_irqchip_data::<C>(info, &mut table_offset);
            let header = info as *mut BootInfo;
            header.write(BootInfo {
                magic: BootInfo::MAGIC,
                byte_len,
                cpuid: u32::try_from(cpuid).expect("BootInfo CPU ID"),
                idmap_pgd: layout.ttbr0.start,
                kernel_phys_base: layout.kernel.start,
                kernel_status: AtomicU32::new(
                    if primary { KernelBootStatus::RELEASED } else { KernelBootStatus::PENDING }
                        .value(),
                ),
                domain_count: cpu.domain_count(),
                irq_count,
                root_task: RootTaskImage {
                    entry: images.root.entry(),
                    stack: images.root_stack,
                    text: EMPTY_REGION,
                    rodata: EMPTY_REGION,
                    data: EMPTY_REGION,
                    bss: EMPTY_REGION,
                },
                app_package: self.app_range,
                cpus,
                private_ram,
                shared_ram,
                devices,
                spi_intids,
                irqchip_data,
                lpi_intids: drivers::boot_lpis::<C>(cpuid),
            });
            let root_task = &mut (*header).root_task;
            image::load_root(
                &images.root,
                images.root_link_base,
                layout.root.start.value(),
                root_task,
            );
            let text = &root_task.text;
            clean_kernel_code::<C>(&PhysRange::from(text.paddr, text.len));
        }

        println!("CPU{cpuid}: Boot layout");
        phys_ranges("Private RAM", cpu.rams().iter().chain(extra));
        phys_ranges("Device MMIO", cpu.devices());
        for (label, range) in [
            ("BootInfo", &layout.bootinfo),
            ("TTBR0 tables", &layout.ttbr0),
            ("TTBR1 tables", &layout.ttbr1),
            ("Kernel image", &layout.kernel),
            ("Root task", &layout.root),
        ] {
            phys_ranges(label, [range]);
        }
        let bootinfo = KERNEL_LINK_BASE - u64::from(byte_len);
        let launch = KernelLaunch { entry: kernel.entry(), bootinfo, pgd: layout.ttbr1.start };
        (launch, layout.bootinfo.start)
    }

    const fn extra_ram<C: LoaderConfig>(&self, cpuid: usize) -> &[PhysRange] {
        if cpuid == C::BOOT_RESOURCES.remaining_cpu && !self.remaining.is_empty() {
            slice::from_ref(&self.remaining)
        } else {
            &[]
        }
    }

    fn plan_cpu<C: LoaderConfig>(&self, cpuid: usize) -> CpuImages<'a> {
        let cpu = &C::CPU_MAP[cpuid];
        let rams = cpu.rams();
        let (kernel, root) = archive::images(&self.kernel, cpuid);
        let kernel =
            Elf64::parse(kernel).unwrap_or_else(|error| panic!("CPU{cpuid} kernel ELF: {error:?}"));
        let root = Elf64::parse(root)
            .unwrap_or_else(|error| panic!("CPU{cpuid} root task ELF: {error:?}"));
        let kernel_len = image::kernel_end(&kernel) - KERNEL_LINK_BASE;
        let (root_span, root_stack) = image::root_layout(&root, 1 << C::VA_BITS);

        let extra = self.extra_ram::<C>(cpuid);
        let range_count = rams.len() + extra.len() + C::SHARED_RAM.len() + cpu.devices().len();
        let spi_count = cpu.spis().len();
        let info_len = INFO_HEADER_SIZE
            + C::CPU_MAP.len() * size_of::<BootCpu>()
            + range_count * size_of::<PhysRange>()
            + align_up(spi_count * size_of::<u16>(), size_of::<u64>())
            + align_up(drivers::irqchip_init_boot_data::<C>().len(), size_of::<u64>())
            + drivers::boot_its_count::<C>() * size_of::<BootIts>();
        let info_len = u64::from(u32::try_from(info_len).expect("BootInfo exceeds maximum length"));
        let root_end = rams.iter().map(|range| range.end.value()).max().unwrap_or(0);
        let root_end = align_down(root_end, PAGE_SIZE);
        let root_start = root_end
            .checked_sub(root_span.end - root_span.start)
            .unwrap_or_else(|| panic!("CPU{cpuid} has no private RAM for its root task"));
        let root_range = PhysRange::new(root_start, root_end);
        assert!(
            memory::available(rams, C::LOADER_RAM, self.loader)
                .any(|area| area.start <= root_range.start && root_range.end <= area.end),
            "CPU{cpuid} root task does not fit at the top of its private RAM"
        );
        assert!(
            root_range.end <= self.loader_tables.start
                || self.loader_tables.end <= root_range.start,
            "CPU{cpuid} root task overlaps loader page tables"
        );
        let ttbr0_pages = if extra.is_empty() {
            cpu.ttbr0_pages()
        } else {
            let mut used = [false; PT_ENTRIES];
            1 + count_pud_tables(rams, 0, &mut used) + count_pud_tables(extra, 0, &mut used)
        };
        let layout =
            Layout::place(root_range, kernel_len, info_len, ttbr0_pages).unwrap_or_else(|| {
                panic!("CPU{cpuid} cannot place the kernel and boot metadata below its root task")
            });
        assert!(
            memory::mapped_ranges(rams, C::LOADER_RAM)
                .any(|area| area.start <= layout.mapped.start && layout.mapped.end <= area.end),
            "CPU{cpuid} kernel entry window must fit in contiguous, mapped private RAM"
        );
        // Entry mapping can override the loader. Actual written pages must avoid the
        // loader's image and page table.
        assert!(
            [self.loader, self.loader_tables]
                .iter()
                .all(|range| layout.kernel.end <= range.start || range.end <= layout.bootinfo.start),
            "CPU{cpuid} kernel and boot metadata overlap loader memory"
        );

        CpuImages { kernel, root, root_link_base: root_span.start, root_stack, layout }
    }
}

/// # Safety
///
/// The caller must reserve storage for the interrupt controller's trailing table and the controller
/// must have been initialized.
unsafe fn write_irqchip_data<C: LoaderConfig>(info: u64, offset: &mut usize) -> BootTable {
    // SAFETY: The trailing table storage and controller mapping are both
    // exclusively managed by the loader.
    unsafe {
        match C::IRQCHIP {
            IrqchipConfig::GicV2(_) => {
                write_table(info, offset, drivers::irqchip_init_boot_data::<C>().iter().copied())
            },
            IrqchipConfig::GicV3(_) => {
                let mut table = write_table(info, offset, drivers::boot_its::<C>());
                table.count *= BootIts::BYTES;
                table
            },
        }
    }
}

/// # Safety
///
/// The start must be aligned to 8 bytes and to `T`. The caller must exclusively own the table and
/// must align the trailing 8-byte padding.
unsafe fn write_table<T: Copy>(
    base: u64,
    offset: &mut usize,
    entries: impl Iterator<Item = T>,
) -> BootTable {
    let start = u32::try_from(*offset).expect("BootInfo table offset");
    let dest = (base + *offset as u64) as *mut T;
    let mut count = 0;
    for entry in entries {
        // SAFETY: The caller has reserved sufficient, aligned, and exclusively writable storage.
        unsafe { dest.add(count).write(entry) };
        count += 1;
    }
    let bytes = count * size_of::<T>();
    let padded = align_up(bytes, size_of::<u64>());
    // SAFETY: The caller reserves space for table entries and trailing padding.
    unsafe { ptr::write_bytes(dest.cast::<u8>().add(bytes), 0, padded - bytes) };
    *offset += padded;
    BootTable { offset: start, count: u32::try_from(count).expect("BootInfo table count") }
}

#[cfg(test)]
mod tests {
    use moa_boot::{KERNEL_OFFSET, PAGE_SIZE, PMD_SIZE};
    use moa_sizes::Sizes;
    use moa_uapi::PhysRange;

    use super::{INFO_HEADER_SIZE, Layout};
    use crate::config::CpuMapEntry;

    #[test]
    fn packs_kernel_pages_against_root_task() {
        let mapped_start = 0x0_fe20_0000;
        let kernel_start = mapped_start + KERNEL_OFFSET;
        let root = PhysRange::new(kernel_start + PAGE_SIZE, kernel_start + PMD_SIZE);
        let info_len = INFO_HEADER_SIZE as u64 + size_of::<PhysRange>() as u64;
        let layout = Layout::place(root, 1, info_len, 2).unwrap();

        assert_eq!(layout.kernel.start.value(), kernel_start);
        assert_eq!(layout.kernel.end, root.start);
        assert_eq!(root.start.value() - (kernel_start + 1), PAGE_SIZE - 1);
        assert_eq!(layout.ttbr1.end, layout.kernel.start);
        assert_eq!(layout.ttbr1.start.value(), kernel_start - 3 * PAGE_SIZE);
        assert_eq!(layout.ttbr0.end, layout.ttbr1.start);
        assert_eq!(layout.ttbr0.start.value(), kernel_start - 5 * PAGE_SIZE);
        assert_eq!(layout.bootinfo.end, layout.ttbr0.start);
        assert_eq!(layout.bootinfo.start.value(), layout.ttbr0.start.value() - info_len);
        assert_eq!(layout.mapped.start.value(), mapped_start);
        assert_eq!(layout.mapped.end, root.end);
    }

    #[test]
    fn bounds_kernel_alignment_gap() {
        let kernel_start = 0x0_fe20_0000 + KERNEL_OFFSET;
        let root = PhysRange::new(kernel_start + PMD_SIZE, kernel_start + 2 * PMD_SIZE);
        let layout = Layout::place(root, 1, INFO_HEADER_SIZE as u64, 2).unwrap();

        assert_eq!(layout.kernel.start.value(), kernel_start);
        assert_eq!(root.start.value() - (kernel_start + 1), PMD_SIZE - 1);
        assert_eq!(root.start.value() - layout.kernel.end.value(), PMD_SIZE - PAGE_SIZE);
    }

    #[test]
    fn ttbr1_reserves_table_pages_at_window_boundaries() {
        let kernel_start = u64::SZ_1T;
        for (span, pages) in [
            (u64::SZ_1G, 3),
            (u64::SZ_1G + PMD_SIZE, 4),
            (u64::SZ_512G, 1 + 1 + 512),
            (u64::SZ_512G + PMD_SIZE, 1 + 2 + 513),
        ] {
            let kernel_len = span - KERNEL_OFFSET;
            let root_start = kernel_start + kernel_len;
            let root = PhysRange::new(root_start, root_start + PAGE_SIZE);
            let layout = Layout::place(root, kernel_len, INFO_HEADER_SIZE as u64, 3).unwrap();
            assert_eq!(layout.ttbr1.start.value(), kernel_start - pages * PAGE_SIZE);
            assert_eq!(layout.ttbr1.end.value(), kernel_start);
            assert_eq!(layout.ttbr0.end, layout.ttbr1.start);
        }
    }

    #[test]
    fn both_table_sets_must_fit_the_prefix() {
        const BASE: u64 = u64::SZ_1T;
        const ROOT: PhysRange =
            PhysRange::new(BASE + KERNEL_OFFSET + PAGE_SIZE, BASE + 2 * KERNEL_OFFSET);
        const CPU: CpuMapEntry = CpuMapEntry::new(
            0,
            0,
            1,
            &[
                PhysRange::new(0, PAGE_SIZE),
                PhysRange::new(2 * PAGE_SIZE, 3 * PAGE_SIZE),
                PhysRange::new(BASE, ROOT.end.value()),
            ],
            &[],
            &[],
        );
        let remaining = KERNEL_OFFSET - 6 * PAGE_SIZE;
        let layout = Layout::place(ROOT, 1, remaining, CPU.ttbr0_pages()).unwrap();
        assert_eq!(layout.ttbr0.end.value() - layout.ttbr0.start.value(), 3 * PAGE_SIZE);
        assert_eq!(layout.bootinfo.start, layout.mapped.start);
        assert!(Layout::place(ROOT, 1, remaining + 1, CPU.ttbr0_pages()).is_none());
    }
}
