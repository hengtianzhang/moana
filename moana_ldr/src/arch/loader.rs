//! 加载器的物理映像范围与启动期 `TTBR0` 页表。

use core::ptr;

use moa_boot::{PAGE_SIZE, PT_ENTRIES};
use moa_uapi::PhysRange;

use super::trap::__boot_panic;
use crate::config::{LoaderConfig, LoaderLayout};
use crate::mmap::{BOOT_MM_DEVICEFLAGS, BOOT_MM_NORMALFLAGS, contiguous_end, map_pud_blocks};

/// 返回加载器从入口到 BSS 末尾的完整物理区间。
pub(crate) fn loader_range() -> PhysRange {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            unsafe extern "C" {
                static _head: u8;
                static _end: u8;
            }
            PhysRange::new((&raw const _head).addr() as u64, (&raw const _end).addr() as u64)
        },
        _ => unreachable!("loader image requires an AArch64 bare-metal softfloat target"),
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
/// `primary` 为当前核在 `C::CPU_MAP` 中的下标，未找到时为 `usize::MAX`。
#[moa_sec_macros::head]
pub(super) unsafe extern "C" fn create_loader_tables<C: LoaderConfig>(
    pgd: u64,
    primary: usize,
) -> LoaderTables {
    let layout = LoaderLayout::new::<C>();
    let image = loader_range();
    let area = C::LOADER_ALLOC_RAM;
    let owner_ram = C::CPU_MAP[layout.allocation_owner].rams();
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
        let clear_pud = |pud| clear_table(pud);
        map_pud_blocks(pgd, C::LOADER_RAM, 0, BOOT_MM_NORMALFLAGS, &mut allocated_end, clear_pud);
        map_pud_blocks(
            pgd,
            layout.mmio,
            layout.device_offset,
            BOOT_MM_DEVICEFLAGS,
            &mut allocated_end,
            clear_pud,
        );
        // 页表写入完成后，丢弃此期间可能进入缓存的旧行。
        invalidate_cache(pgd, PAGE_SIZE);
        invalidate_cache(start, allocated_end - start);
    }
    LoaderTables { device_offset: layout.device_offset, allocated_end }
}

unsafe fn clear_table(phys: u64) {
    // SAFETY: 调用方提供对齐、独占的页。逐项写零，避免生成早期 memset 调用。
    unsafe {
        invalidate_cache(phys, PAGE_SIZE);
        for index in 0..PT_ENTRIES {
            ptr::write_volatile((phys as *mut u64).add(index), 0);
        }
    }
}

/// 无效化对齐到页的物理区间，首尾均在独占页内。
#[moa_sec_macros::head]
unsafe fn invalidate_cache(start: u64, len: u64) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use moa_barrier::system_complete;

            system_complete();
            // SAFETY: 调用方保证地址对应独占的物理页，当前在 EL1 且 MMU 关闭。
            unsafe {
                core::arch::asm!(
                    "mrs {step}, ctr_el0",
                    "ubfx {step}, {step}, #16, #4",
                    "lsl {step}, {word_size}, {step}",
                    "2: dc ivac, {address}",
                    "add {address}, {address}, {step}",
                    "cmp {address}, {end}",
                    "b.lo 2b",
                    address = inout(reg) start => _,
                    end = in(reg) start + len,
                    word_size = in(reg) 4_u64,
                    step = out(reg) _,
                    options(nostack),
                );
            }
            system_complete();
        },
        _ => {
            let _ = (start, len);
            unreachable!("loader cache maintenance requires an AArch64 bare-metal softfloat target")
        },
    }
}
