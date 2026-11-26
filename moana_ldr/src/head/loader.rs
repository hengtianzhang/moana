//! 在开启 MMU 前建立加载器的 `TTBR0` 页表。

use core::{mem, ptr};

use moa_align::{align_down, align_up, is_aligned};
use moa_boot::PhysRange;
use moa_uapi::PhysAddr;

use super::handoff::loader_range;
use super::trap::__boot_panic;
use crate::config::LdrConfig;
use crate::mmap::{
    BOOT_MM_DEVICEFLAGS, BOOT_MM_NORMALFLAGS, DESC_TABLE, ENTRIES, PAGE_SIZE, PGD_WINDOW_SIZE,
    PUD_BLOCK_SIZE, contiguous_end,
};

struct PageAllocator {
    next: u64,
    end: u64,
}

impl PageAllocator {
    const fn allocate(&mut self) -> Option<u64> {
        let next = self.next + PAGE_SIZE;
        if next > self.end {
            return None;
        }
        Some(mem::replace(&mut self.next, next))
    }
}

/// 按 `AArch64` C ABI 在 `x0` 和 `x1` 中返回给主核入口的建表结果。
#[derive(Debug)]
#[repr(C)]
pub(super) struct LoaderTables {
    device_offset: u64,
    allocated_end: u64,
}

/// 建立包含 RAM 恒等映射与 Device 窗口的页表。
///
/// # Safety
/// 只能由启动主核在 MMU 和数据缓存关闭时调用。
/// `pgd` 须指向链接器预留的可写页，配置的分配区须为主核独占的可写 RAM。
#[moa_sec_macros::head]
pub(super) unsafe extern "C" fn create_loader_tables<C: LdrConfig>(pgd: u64) -> LoaderTables {
    // SAFETY: 调用方保证 PGD 和分配区对应本次启动可用的独占物理内存。
    let tables = unsafe { build_tables::<C>(pgd, loader_range()) };
    tables.unwrap_or_else(|| {
        // SAFETY: 主核仍处于 EL1，串口和 BSS 尚未初始化，直接停等。
        unsafe { __boot_panic() }
    })
}

unsafe fn build_tables<C: LdrConfig>(pgd: u64, image: PhysRange) -> Option<LoaderTables> {
    let ram = C::LOADER_RAM;
    let mmio = C::LOADER_MMIO;
    let area = C::LOADER_ALLOC_RAM;
    if C::VA_BITS != 48 || ram.is_empty() {
        return None;
    }
    let va_limit = 1 << C::VA_BITS;
    let pa_limit = PhysAddr::from(1 << C::PA_BITS.min(C::VA_BITS));
    if ram.iter().chain(mmio).any(|range| range.is_empty() || range.end > pa_limit)
        || mmio.iter().any(|device| {
            ram.iter().any(|memory| device.start < memory.end && memory.start < device.end)
        })
    {
        return None;
    }
    if image.is_empty()
        || contiguous_end(ram, image.start) < image.end
        || area.is_empty()
        || !is_aligned(area.start.value(), PAGE_SIZE)
        || !is_aligned(area.end.value(), PAGE_SIZE)
        || contiguous_end(ram, area.start) < area.end
        || (area.start < image.end && image.start < area.end)
    {
        return None;
    }

    let ram_end = ram.iter().map(|range| range.end.value()).max()?;
    let device_offset = if mmio.is_empty() {
        0
    } else {
        let first = mmio.iter().map(|range| range.start.value()).min()?;
        let end = mmio.iter().map(|range| range.end.value()).max()?;
        let device_start = align_down(first, PUD_BLOCK_SIZE);
        let virtual_start = align_up(ram_end, PUD_BLOCK_SIZE);
        if virtual_start + (align_up(end, PUD_BLOCK_SIZE) - device_start) > va_limit {
            return None;
        }
        virtual_start.wrapping_sub(device_start)
    };

    let start = area.start.value().max(PAGE_SIZE);
    let mut allocator = PageAllocator { next: start, end: area.end.value() };
    // SAFETY: PGD 位于映像内，所有新 PUD 均来自已校验的独占分配区。
    unsafe {
        clear_table(pgd);
        map_blocks(pgd, ram, 0, BOOT_MM_NORMALFLAGS, &mut allocator)?;
        map_blocks(pgd, mmio, device_offset, BOOT_MM_DEVICEFLAGS, &mut allocator)?;
        // 页表写入完成后，丢弃此期间可能进入缓存的旧行。
        invalidate_cache(pgd, PAGE_SIZE);
        invalidate_cache(start, allocator.next - start);
    }
    Some(LoaderTables { device_offset, allocated_end: allocator.next })
}

unsafe fn map_blocks(
    pgd: u64,
    ranges: &[PhysRange],
    offset: u64,
    flags: u64,
    allocator: &mut PageAllocator,
) -> Option<()> {
    for range in ranges {
        let mut phys = align_down(range.start.value(), PUD_BLOCK_SIZE);
        while phys < range.end.value() {
            let virt = phys.wrapping_add(offset);
            let root_slot = (virt / PGD_WINDOW_SIZE) as usize;
            let block_index = ((virt / PUD_BLOCK_SIZE) % ENTRIES as u64) as usize;
            // SAFETY: 虚拟地址已限于 TTBR0 范围，PGD 已清零且当前尚未启用。
            unsafe {
                let pgd_entry = (pgd as *mut u64).add(root_slot);
                let entry = pgd_entry.read();
                let pud = if entry == 0 {
                    let pud = allocator.allocate()?;
                    clear_table(pud);
                    pgd_entry.write(pud | DESC_TABLE);
                    pud
                } else {
                    entry & !(PAGE_SIZE - 1)
                };
                (pud as *mut u64).add(block_index).write(phys | flags);
            }
            phys += PUD_BLOCK_SIZE;
        }
    }
    Some(())
}

unsafe fn clear_table(phys: u64) {
    // SAFETY: 调用方提供对齐、独占的页。逐项写零，避免生成早期 memset 调用。
    unsafe {
        invalidate_cache(phys, PAGE_SIZE);
        for index in 0..ENTRIES {
            ptr::write_volatile((phys as *mut u64).add(index), 0);
        }
    }
}

/// 无效化对齐到页的物理区间，首尾均在独占页内。
#[moa_sec_macros::head]
unsafe fn invalidate_cache(start: u64, len: u64) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: 调用方保证地址对应独占的物理页，当前在 EL1 且 MMU 关闭。
            unsafe {
                core::arch::asm!(
                    "dsb sy",
                    "mrs {step}, ctr_el0",
                    "ubfx {step}, {step}, #16, #4",
                    "lsl {step}, {word_size}, {step}",
                    "2: dc ivac, {address}",
                    "add {address}, {address}, {step}",
                    "cmp {address}, {end}",
                    "b.lo 2b",
                    "dsb sy",
                    address = inout(reg) start => _,
                    end = in(reg) start + len,
                    word_size = in(reg) 4_u64,
                    step = out(reg) _,
                    options(nostack),
                );
            }
        }
        _ => {
            let _ = (start, len);
            unreachable!("loader cache maintenance requires an AArch64 bare-metal softfloat target")
        }
    }
}
