//! 规划并装载各核的启动映像、启动信息和入口页表。

use core::mem::{align_of, size_of};
use core::ptr;
use core::sync::atomic::AtomicU32;

use moa_align::{align_down, align_up};
use moa_boot::{
    BootInfo, BootTable, KERNEL_LINK_BASE, KERNEL_OFFSET, KERNEL_WINDOW_BASE, KernelBootStatus,
    PhysRange,
};
use moa_cpio::CpioArchive;
use moa_elf::{Elf64, SegmentFlags};
use moa_uapi::PhysAddr;

use super::{archive, image, memory};
use crate::config::{self, LoaderConfig};
use crate::head::clean_kernel_code;
use crate::mmap::{PAGE_SIZE, PMD_BLOCK_SIZE, PUD_BLOCK_SIZE, phys_ranges, write_kernel_tables};

const KERNEL_WINDOW_END: u64 = KERNEL_WINDOW_BASE + PUD_BLOCK_SIZE;
const INFO_HEADER_SIZE: usize = align_up(size_of::<BootInfo>(), align_of::<PhysRange>());

/// 放行一个 CPU 时交给该核的入口状态。
#[derive(Clone, Copy, Debug)]
pub(crate) struct KernelLaunch {
    pub(crate) entry: u64,
    /// 传给内核入口的启动信息虚拟地址。
    pub(crate) bootinfo: u64,
    pub(crate) pgd: PhysAddr,
}

#[derive(Debug)]
struct Layout {
    root: PhysRange,
    kernel: PhysRange,
    bootinfo: PhysRange,
    tables: PhysRange,
    mapped: PhysRange,
}

impl Layout {
    fn place(root: PhysRange, kernel_len: u64, info_len: u64) -> Option<Self> {
        let kernel_len = align_up(kernel_len, PAGE_SIZE);
        let kernel_start = align_down(root.start.value().checked_sub(kernel_len)?, PMD_BLOCK_SIZE);
        let kernel_end = kernel_start + kernel_len;
        let mapped_start = kernel_start.checked_sub(KERNEL_OFFSET)?;
        let mapped_end = align_up(kernel_end, PMD_BLOCK_SIZE);
        let tables_start = kernel_start - 3 * PAGE_SIZE;
        let info_start =
            align_down(tables_start.checked_sub(info_len)?, align_of::<BootInfo>() as u64);
        if info_start < mapped_start || mapped_end - mapped_start > PUD_BLOCK_SIZE {
            return None;
        }

        Some(Self {
            root,
            kernel: PhysRange::new(kernel_start, kernel_end),
            bootinfo: PhysRange::new(info_start, tables_start),
            tables: PhysRange::new(tables_start, kernel_start),
            mapped: PhysRange::new(mapped_start, mapped_end),
        })
    }
}

#[derive(Debug)]
struct CpuImages<'a> {
    kernel: Elf64<'a>,
    root: Elf64<'a>,
    root_link_base: u64,
    layout: Layout,
}

/// 启动包和已经校验的物理内存分配条件。
#[derive(Debug)]
pub(crate) struct PreparedPackages<'a> {
    kernel: CpioArchive<'a>,
    app_range: PhysRange,
    loader: PhysRange,
    loader_tables: PhysRange,
}

impl<'a> PreparedPackages<'a> {
    pub(super) fn new<C: LoaderConfig>(
        kernel: &'a [u8],
        app_range: PhysRange,
        loader: PhysRange,
        loader_tables: PhysRange,
    ) -> Self {
        let packages = Self { kernel: CpioArchive::new(kernel), app_range, loader, loader_tables };
        for cpuid in 0..C::CPU_MAP.len() {
            let _ = packages.plan_cpu::<C>(cpuid);
        }
        packages
    }

    /// 完成指定 CPU 的装载和缓存维护，返回入口状态及启动信息的物理地址。
    /// # Safety
    /// 同一逻辑 CPU 只可装载一次，期间目标核须还在加载器等待放行。
    /// 静态配置须如实描述本次启动可写的物理内存及其恒等映射。
    pub(crate) unsafe fn load_cpu<C: LoaderConfig>(
        &self,
        cpuid: usize,
    ) -> (KernelLaunch, PhysAddr) {
        let images = self.plan_cpu::<C>(cpuid);
        let kernel = images.kernel;
        let layout = images.layout;
        let cpu = &C::CPU_MAP[cpuid];

        // SAFETY: 布局已验证所有目标范围可独占写入，且与加载器和其他核的 RAM 分开。
        let root_task = unsafe {
            image::load_root(images.root, images.root_link_base, layout.root.start.value())
        };
        let root_text = root_task.text.paddr.value();
        clean_kernel_code::<C>(PhysRange::new(root_text, root_text + root_task.text.len));
        for segment in kernel.load_segments() {
            let paddr = layout.kernel.start.value() + (segment.vaddr() - KERNEL_LINK_BASE);
            // SAFETY: 各段的物理区间均在当前 CPU 的装载范围内，且段之间不重叠。
            unsafe { image::load_segment(segment, paddr) };
            if segment.flags().contains(SegmentFlags::EXECUTE) {
                clean_kernel_code::<C>(PhysRange::new(paddr, paddr + segment.memsz()));
            }
        }
        // SAFETY: 布局已保留三张连续、独占且可写的页，并校验了映射范围和对齐。
        unsafe { write_kernel_tables(layout.tables.start, layout.mapped) };

        let info = layout.bootinfo.start.value();
        let byte_len =
            u32::try_from(layout.kernel.start.value() - info).expect("BootInfo span length");
        let mut table_offset = INFO_HEADER_SIZE;
        // SAFETY: 布局为头部和尾随表预留了足够且对齐的空间，目标核尚未获准读取。
        unsafe {
            let affinities = C::CPU_MAP.iter().map(|cpu| cpu.mpidr_affinity);
            let cpu_affinities = write_table(info, &mut table_offset, affinities);
            let private_ram = write_table(info, &mut table_offset, cpu.rams.iter().copied());
            let shared_ram = write_table(info, &mut table_offset, C::SHARED_RAM.iter().copied());
            let devices = write_table(info, &mut table_offset, cpu.devices.iter().copied());
            let spi_intids =
                write_table(info, &mut table_offset, config::spi_intids::<C>(cpu.mpidr_affinity));
            let padding = align_up(table_offset, size_of::<u64>()) - table_offset;
            ptr::write_bytes((info + table_offset as u64) as *mut u8, 0, padding);
            (info as *mut BootInfo).write(BootInfo {
                magic: BootInfo::MAGIC,
                byte_len,
                cpuid: u32::try_from(cpuid).expect("BootInfo CPU ID"),
                kernel_phys_base: layout.kernel.start,
                kernel_status: AtomicU32::new(KernelBootStatus::PENDING.value()),
                root_task,
                app_package: self.app_range,
                cpu_affinities,
                private_ram,
                shared_ram,
                devices,
                spi_intids,
            });
        }

        println!("CPU{cpuid}: Boot layout");
        phys_ranges("Private RAM", cpu.rams.iter().copied());
        phys_ranges("Device MMIO", cpu.devices.iter().copied());
        for (label, range) in [
            ("Mapped RAM", layout.mapped),
            ("BootInfo", layout.bootinfo),
            ("Boot page tables", layout.tables),
            ("Kernel image", layout.kernel),
            ("Root task", layout.root),
        ] {
            phys_ranges(label, [range]);
        }
        let bootinfo = KERNEL_LINK_BASE - u64::from(byte_len);
        let launch = KernelLaunch { entry: kernel.entry(), bootinfo, pgd: layout.tables.start };
        (launch, layout.bootinfo.start)
    }

    fn plan_cpu<C: LoaderConfig>(&self, cpuid: usize) -> CpuImages<'a> {
        let cpu = &C::CPU_MAP[cpuid];
        let (kernel, root) = archive::images(self.kernel, cpuid);
        let kernel =
            Elf64::parse(kernel).unwrap_or_else(|error| panic!("CPU{cpuid} kernel ELF: {error:?}"));
        let root = Elf64::parse(root)
            .unwrap_or_else(|error| panic!("CPU{cpuid} root task ELF: {error:?}"));
        let kernel_len =
            image::kernel_end(kernel, KERNEL_LINK_BASE..KERNEL_WINDOW_END) - KERNEL_LINK_BASE;
        let root_span = image::root_span(root, 1 << C::VA_BITS);

        let range_count = cpu.rams.len() + C::SHARED_RAM.len() + cpu.devices.len();
        let spi_count = config::spi_intids::<C>(cpu.mpidr_affinity).count();
        let info_len = INFO_HEADER_SIZE
            + C::CPU_MAP.len() * size_of::<u64>()
            + range_count * size_of::<PhysRange>()
            + align_up(spi_count * size_of::<u16>(), size_of::<u64>());
        let info_len = u64::from(u32::try_from(info_len).expect("BootInfo exceeds maximum length"));
        let root_end = cpu.rams.iter().map(|range| range.end.value()).max().unwrap_or(0);
        let root_end = align_down(root_end, PAGE_SIZE);
        let root_start = root_end
            .checked_sub(root_span.end - root_span.start)
            .unwrap_or_else(|| panic!("CPU{cpuid} has no private RAM for its root task"));
        let root_range = PhysRange::new(root_start, root_end);
        assert!(
            memory::available(cpu.rams, C::LOADER_RAM, self.loader)
                .any(|area| area.start <= root_range.start && root_range.end <= area.end),
            "CPU{cpuid} root task does not fit at the top of its private RAM"
        );
        assert!(
            root_range.end <= self.loader_tables.start
                || self.loader_tables.end <= root_range.start,
            "CPU{cpuid} root task overlaps loader page tables"
        );
        let layout = Layout::place(root_range, kernel_len, info_len).unwrap_or_else(|| {
            panic!("CPU{cpuid} cannot place the kernel and boot metadata below its root task")
        });
        assert!(
            memory::mapped_ranges(cpu.rams, C::LOADER_RAM)
                .any(|area| area.start <= layout.mapped.start && layout.mapped.end <= area.end),
            "CPU{cpuid} kernel entry window must fit in contiguous, mapped private RAM"
        );
        // 入口映射可以覆盖加载器，实际写入的页须避开加载器的映像和页表。
        assert!(
            [self.loader, self.loader_tables]
                .iter()
                .all(|range| layout.kernel.end <= range.start || range.end <= layout.bootinfo.start),
            "CPU{cpuid} kernel and boot metadata overlap loader memory"
        );

        CpuImages { kernel, root, root_link_base: root_span.start, layout }
    }
}

/// # Safety
/// `base + offset` 须按 `T` 对齐，目标存储须能容纳整张表，且由调用方独占。
unsafe fn write_table<T: Copy>(
    base: u64,
    offset: &mut usize,
    entries: impl Iterator<Item = T>,
) -> BootTable {
    let start = u32::try_from(*offset).expect("BootInfo table offset");
    let dest = (base + *offset as u64) as *mut T;
    let mut count = 0;
    for entry in entries {
        // SAFETY: 调用方预留了足够、对齐且可独占写入的存储。
        unsafe { dest.add(count).write(entry) };
        count += 1;
    }
    *offset += count * size_of::<T>();
    BootTable { offset: start, count: u32::try_from(count).expect("BootInfo table count") }
}

#[cfg(test)]
mod tests {
    use moa_boot::{KERNEL_OFFSET, PhysRange};

    use super::{INFO_HEADER_SIZE, Layout};
    use crate::mmap::{PAGE_SIZE, PMD_BLOCK_SIZE};

    #[test]
    fn packs_kernel_pages_against_root_task() {
        let mapped_start = 0x0_fe20_0000;
        let kernel_start = mapped_start + KERNEL_OFFSET;
        let root = PhysRange::new(kernel_start + PAGE_SIZE, kernel_start + PMD_BLOCK_SIZE);
        let info_len = INFO_HEADER_SIZE as u64 + size_of::<PhysRange>() as u64;
        let layout = Layout::place(root, 1, info_len).unwrap();

        assert_eq!(layout.kernel.start.value(), kernel_start);
        assert_eq!(layout.kernel.end, root.start);
        assert_eq!(root.start.value() - (kernel_start + 1), PAGE_SIZE - 1);
        assert_eq!(layout.tables.end, layout.kernel.start);
        assert_eq!(layout.bootinfo.end, layout.tables.start);
        assert_eq!(layout.bootinfo.start.value(), layout.tables.start.value() - info_len);
        assert_eq!(layout.mapped.start.value(), mapped_start);
        assert_eq!(layout.mapped.end, root.end);
    }

    #[test]
    fn bounds_kernel_alignment_gap() {
        let kernel_start = 0x0_fe20_0000 + KERNEL_OFFSET;
        let root = PhysRange::new(kernel_start + PMD_BLOCK_SIZE, kernel_start + 2 * PMD_BLOCK_SIZE);
        let layout = Layout::place(root, 1, INFO_HEADER_SIZE as u64).unwrap();

        assert_eq!(layout.kernel.start.value(), kernel_start);
        assert_eq!(root.start.value() - (kernel_start + 1), PMD_BLOCK_SIZE - 1);
        assert_eq!(root.start.value() - layout.kernel.end.value(), PMD_BLOCK_SIZE - PAGE_SIZE);
    }
}
