// SPDX-License-Identifier: Apache-2.0
//! 从加载器交接的信息登记本核内存和启动占用区间。

use core::{ptr, slice};

use moa_align::{align_down, align_up};
use moa_boot::{BootInfo, BootTable, PhysRange};
use moa_sizes::Sizes;

use crate::config::{IrqchipConfig, KernelConfig};
use crate::memblock::{MemBlockError, MemBlockType, Memblock, Result};
use crate::mmap::kernel_to_phys;

/// 登记本核内存和启动占用区间。
///
/// # Safety
/// 加载器须按交接协议映射启动信息块及内核入口窗口，各尾随表在调用期间须有效且只读。
#[moa_sec_macros::init]
pub(super) unsafe fn init_memblock<C: KernelConfig>(
    memblock: &mut Memblock,
    info: &BootInfo,
) -> Result<()> {
    let ranges = |table: BootTable| -> &[PhysRange] {
        let addr = ptr::from_ref(info).addr() + table.offset as usize;
        // SAFETY: 加载器保证表位于启动映射中，按 PhysRange 对齐且表项已初始化。
        unsafe { slice::from_raw_parts(ptr::with_exposed_provenance(addr), table.count as usize) }
    };
    for &range in ranges(info.private_ram) {
        memblock.add_memory(range)?;
    }
    for &range in ranges(info.shared_ram) {
        memblock.add_share(range)?;
    }
    let app = info.app_package;
    if app.start != app.end && !contains(memblock.share(), app) {
        return Err(MemBlockError::InvalidRange);
    }
    for &range in ranges(info.devices) {
        memblock.add_device(range)?;
    }
    let devices = memblock.device();
    let overlaps_irqchip = match C::IRQCHIP {
        IrqchipConfig::GicV2 { distributor, cpu_interface } => {
            devices.overlaps(PhysRange::from(distributor, u64::SZ_4K))
                || devices.overlaps(PhysRange::from(cpu_interface, u64::SZ_8K))
        },
        IrqchipConfig::GicV3 { distributor, redistributors } => {
            devices.overlaps(PhysRange::from(distributor, u64::SZ_64K))
                || redistributors.iter().any(|&range| devices.overlaps(range))
        },
    };
    if overlaps_irqchip {
        return Err(MemBlockError::InvalidRange);
    }

    // BootInfo 和两套仍在使用的页表紧接内核映像之前。
    let bootinfo_phys = kernel_to_phys(ptr::from_ref(info).addr() as u64);
    let kernel_end = kernel_to_phys(kernel_end_virt());
    reserve_pages(memblock, bootinfo_phys.value(), kernel_end.value())?;
    let root = &info.root_task;
    for segment in [root.text, root.rodata, root.data, root.bss] {
        if segment.len != 0 {
            let start = segment.paddr.value();
            let end = start.checked_add(segment.len).ok_or(MemBlockError::InvalidRange)?;
            reserve_pages(memblock, start, end)?;
        }
    }
    Ok(())
}

fn contains(table: &MemBlockType, range: PhysRange) -> bool {
    !range.is_empty()
        && table.find(range.start).is_some_and(|i| range.end <= table.regions()[i].end)
}

fn reserve_pages(memblock: &mut Memblock, start: u64, end: u64) -> Result<()> {
    if end > u64::MAX - (u64::SZ_4K - 1) {
        return Err(MemBlockError::InvalidRange);
    }
    let pages = PhysRange::new(align_down(start, u64::SZ_4K), align_up(end, u64::SZ_4K));
    if !contains(memblock.memory(), pages) {
        return Err(MemBlockError::InvalidRange);
    }
    memblock.reserve(pages)
}

fn kernel_end_virt() -> u64 {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            unsafe extern "C" {
                static __kernel_end: u8;
            }
            (&raw const __kernel_end).addr() as u64
        }
        _ => unreachable!(),
    }
}
