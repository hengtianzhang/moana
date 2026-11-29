//! 在开启 MMU 前建立加载器的 `TTBR0` 页表。

use core::ptr;

use moa_align::align_down;
use moa_boot::PhysRange;

use super::handoff::loader_range;
use super::trap::__boot_panic;
use crate::config::{LoaderConfig, LoaderLayout};
use crate::mmap::{
    BOOT_MM_DEVICEFLAGS, BOOT_MM_NORMALFLAGS, DESC_TABLE, ENTRIES, PAGE_SIZE, PGD_WINDOW_SIZE,
    PUD_BLOCK_SIZE, contiguous_end,
};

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
/// `primary` 为当前核在 `C::CPU_MAP` 中的下标，未找到时为 `usize::MAX`。
#[moa_sec_macros::head]
pub(super) unsafe extern "C" fn create_loader_tables<C: LoaderConfig>(
    pgd: u64,
    primary: usize,
) -> LoaderTables {
    let layout = const { LoaderLayout::new::<C>() };
    let image = loader_range();
    let area = C::LOADER_ALLOC_RAM;
    let owner_ram = C::CPU_MAP[layout.allocation_owner].ram;
    if primary != layout.allocation_owner
        || image.is_empty()
        || contiguous_end(owner_ram, image.start) < image.end
        || (area.start < image.end && image.start < area.end)
    {
        // SAFETY: 主核仍处于 EL1，串口和 BSS 尚未初始化，直接停等。
        unsafe { __boot_panic() }
    }

    let start = layout.allocation_start;
    let mut allocated_end = start;
    // SAFETY: PGD 位于映像内，所有新 PUD 均来自已校验的独占分配区。
    unsafe {
        clear_table(pgd);
        map_blocks(pgd, C::LOADER_RAM, 0, BOOT_MM_NORMALFLAGS, &mut allocated_end);
        map_blocks(
            pgd,
            C::LOADER_MMIO,
            layout.device_offset,
            BOOT_MM_DEVICEFLAGS,
            &mut allocated_end,
        );
        // 页表写入完成后，丢弃此期间可能进入缓存的旧行。
        invalidate_cache(pgd, PAGE_SIZE);
        invalidate_cache(start, allocated_end - start);
    }
    LoaderTables { device_offset: layout.device_offset, allocated_end }
}

unsafe fn map_blocks(
    pgd: u64,
    ranges: &[PhysRange],
    offset: u64,
    flags: u64,
    allocated_end: &mut u64,
) {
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
                    let pud = *allocated_end;
                    *allocated_end += PAGE_SIZE;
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
