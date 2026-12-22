// SPDX-License-Identifier: Apache-2.0
//! 从加载器交接的信息登记本核内存和启动占用区间。

use core::sync::atomic::Ordering;

use moa_barrier::cpu_relax;
use moa_boot::{BootInfo, IrqchipConfig, KernelBootStatus, PAGE_SIZE, Result as BootResult};
use moa_sizes::Sizes;
use moa_uapi::{PhysAddr, PhysRange};

use super::{MemBlockError, MemBlockType, Memblock, Result};
use crate::arch;
use crate::config::KernelConfig;
use crate::init::layout;

/// 登记本核内存和启动占用区间。
///
/// # Safety
/// 加载器须按交接协议映射启动信息块及内核入口窗口，各尾随表在调用期间须有效且只读。
#[moa_sec_macros::init]
pub(crate) unsafe fn init_memblock<C: KernelConfig>(
    memblock: &mut Memblock,
    info: &BootInfo,
) -> BootResult<()> {
    let ram_end = PhysAddr::from(C::PHYS_BASE.value() + arch::RAM_WINDOW_SIZE);
    // SAFETY: 加载器提供的私有 RAM 区间表在启动期间有效且只读。
    for range in unsafe { info.private_ram() } {
        // 启动对象和普通页均从 RAM 线性窗口覆盖的物理内存分配。
        let end = range.end.min(ram_end);
        if range.start < end {
            memblock.add_memory(&PhysRange { start: range.start, end })?;
        }
    }
    // SAFETY: 加载器提供的共享 RAM 区间表在启动期间有效且只读。
    for range in unsafe { info.shared_ram() } {
        memblock.add_share(range)?;
    }
    // SAFETY: 加载器提供的设备区间表在启动期间有效且只读。
    for range in unsafe { info.devices() } {
        memblock.add_device(range)?;
    }
    let devices = memblock.device();
    if arch::irqchip_mmio_ranges::<C>().iter().any(|range| devices.overlaps(range)) {
        return Err(KernelBootStatus::MEMBLOCK_FAILED);
    }
    let app = &info.app_package;
    if app.start != app.end {
        if app.is_empty()
            || app.start < C::PHYS_BASE
            || app.end.value() > u64::MAX - (PAGE_SIZE - 1)
        {
            return Err(KernelBootStatus::MEMBLOCK_FAILED);
        }
        let pages = layout::app_package_pages(app);
        if pages.end > ram_end
            || memblock.memory().overlaps(&pages)
            || devices.overlaps(&pages)
            || arch::irqchip_mmio_ranges::<C>().iter().any(|range| overlaps(&pages, range))
            || memblock.share().overlaps(&pages)
        {
            return Err(KernelBootStatus::MEMBLOCK_FAILED);
        }
    }

    if matches!(C::IRQCHIP, IrqchipConfig::GicV3(_)) {
        // SAFETY: 启动配置已校验 ITS 尾表。
        let instances = unsafe { info.its() };
        let app_pages = layout::app_package_pages(app);
        let irqchip = arch::irqchip_mmio_ranges::<C>();
        for (i, its) in instances.iter().enumerate() {
            let range = &its.mmio();
            if memblock.memory().overlaps(range)
                || memblock.share().overlaps(range)
                || devices.overlaps(range)
                || overlaps(range, &app_pages)
                || irqchip.iter().any(|reserved| overlaps(range, reserved))
                || instances[..i].iter().any(|other| overlaps(range, &other.mmio()))
            {
                return Err(KernelBootStatus::MEMBLOCK_FAILED);
            }
        }
    }

    for range in [layout::bootinfo_range(info), layout::kernel_image(info)] {
        if !contains(memblock.memory(), &range) {
            return Err(KernelBootStatus::MEMBLOCK_FAILED);
        }
        memblock.reserve(&range)?;
    }
    let root = &info.root_task;
    for segment in [&root.text, &root.rodata, &root.data, &root.bss] {
        if segment.len != 0 {
            let start = segment.paddr.value();
            let end = start.checked_add(segment.len).ok_or(MemBlockError::InvalidRange)?;
            reserve_pages(memblock, start, end)?;
        }
    }
    Ok(())
}

#[inline(always)]
fn overlaps(range: &PhysRange, other: &PhysRange) -> bool {
    !other.is_empty() && range.start < other.end && other.start < range.end
}

#[moa_sec_macros::init]
fn contains(table: &MemBlockType, range: &PhysRange) -> bool {
    !range.is_empty()
        && table.find(range.start).is_some_and(|i| range.end <= table.regions()[i].end)
}

#[moa_sec_macros::init]
fn reserve_pages(memblock: &mut Memblock, start: u64, end: u64) -> Result<()> {
    if end > u64::MAX - (u64::SZ_4K - 1) {
        return Err(MemBlockError::InvalidRange);
    }
    let pages = PhysRange::new(
        moa_align::align_down(start, u64::SZ_4K),
        moa_align::align_up(end, u64::SZ_4K),
    );
    if !contains(memblock.memory(), &pages) {
        return Err(MemBlockError::InvalidRange);
    }
    memblock.reserve(&pages)
}

/// 等待加载器结束对启动块的访问，再回收启动块和内核初始化段。
#[moa_sec_macros::init]
pub(crate) fn reclaim_boot_memory(memblock: &mut Memblock, info: &BootInfo) -> BootResult<()> {
    let released = KernelBootStatus::RELEASED.value();
    if info.kernel_status.load(Ordering::Acquire) != released {
        info.report_kernel_status(KernelBootStatus::ACK);
        while info.kernel_status.load(Ordering::Acquire) != released {
            cpu_relax();
        }
    }

    let init = layout::kernel_init(info);
    memblock.free(&layout::bootinfo_range(info))?;
    memblock.free(&init)?;
    Ok(())
}
