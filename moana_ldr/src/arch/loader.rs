//! The loader's physical image range corresponds to the startup period `TTBR0` page table.

use core::ptr;

use moa_boot::{PAGE_SIZE, PT_ENTRIES};
use moa_uapi::PhysRange;

use super::trap::__boot_panic;
use crate::config::{LoaderConfig, LoaderLayout};
use crate::mmap::{BOOT_MM_DEVICEFLAGS, BOOT_MM_NORMALFLAGS, contiguous_end, map_pud_blocks};

/// Return the complete physical range from loader entry to the end of BSS.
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

/// Page table setup result returned to the primary entry in `x0` and `x1`
/// under the `AArch64` C ABI.
#[derive(Debug)]
#[repr(C)]
pub(super) struct LoaderTables {
    device_offset: u64,
    allocated_end: u64,
}

/// Build a page table containing a RAM identity mapping and a Device window.
///
/// # Safety
///
/// Only the primary core may call this, with its MMU and data cache disabled.
/// `pgd` must point to a writable page reserved by the linker. The configured allocation region
/// must be writable RAM exclusive to the primary core.
/// `primary` is the index of the current core in `C::CPU_MAP`. It is `usize::MAX` if not found.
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
        // SAFETY: The primary core is still in EL1. The serial port and BSS are
        // uninitialized, so halt here.
        unsafe { __boot_panic() }
    }

    let start = layout.allocation_start;
    let mut allocated_end = start;
    // SAFETY: PGD is located within the image, and all new PUDs originate from a validated
    // exclusive allocation region.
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
        // After the page table write completes, discard the old entry that might have been cached
        // during this period.
        invalidate_cache(pgd, PAGE_SIZE);
        invalidate_cache(start, allocated_end - start);
    }
    LoaderTables { device_offset: layout.device_offset, allocated_end }
}

unsafe fn clear_table(phys: u64) {
    // SAFETY: Caller provides aligned, exclusive pages. Write zeros individually to avoid
    // generating early memset calls.
    unsafe {
        invalidate_cache(phys, PAGE_SIZE);
        for index in 0..PT_ENTRIES {
            ptr::write_volatile((phys as *mut u64).add(index), 0);
        }
    }
}

/// Invalidate alignment-to-page physical regions, with both ends within exclusive pages.
#[moa_sec_macros::head]
unsafe fn invalidate_cache(start: u64, len: u64) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use moa_barrier::system_complete;

            system_complete();
            // SAFETY: The caller guarantees that the address corresponds to a physically exclusive
            // page. Currently at EL1 with MMU disabled.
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
