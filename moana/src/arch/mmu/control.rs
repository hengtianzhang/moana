// SPDX-License-Identifier: Apache-2.0
//! Address translation control for this core.

use moa_boot::TCR_EPD0;
use moa_uapi::PhysAddr;

use crate::arch::regs;
use crate::config::KernelConfig;

const TCR_AS: u64 = 1 << 36;

/// When returning to user space, retain the current address space. The actual `TTBR0` value has the
/// `CnP` bit set to zero, with the least significant bit available for marking.
pub(crate) const KEEP_VSPACE: u64 = 1;

/// Combine the physical address of the root table with this core's address space identifier.
pub(crate) const fn mmu_value(root: PhysAddr, asid: u16) -> u64 {
    root.value() | ((asid as u64) << 48)
}

/// Generate the `TCR_EL1` value after enabling low-address traversal based on the current
/// translation configuration of this core.
#[inline(always)]
pub(crate) fn root_tcr<C: KernelConfig>() -> u64 {
    let asid = const { if C::ASID_BITS == 16 { TCR_AS } else { 0 } };
    (regs::tcr_el1() & !(TCR_EPD0 | TCR_AS)) | asid
}

/// Enable the first user-space low-address translation using this core's first user ASID.
///
/// # Safety
///
/// The caller must ensure that the current state is `EL1h`, exceptions are masked, low-address
/// translation is disabled and has completed invalidation, and the pgd points to a complete, fully
/// constructed page table that is valid during task execution.
#[moa_sec_macros::init]
pub(crate) unsafe fn install_root_mmu<C: KernelConfig>(pgd: PhysAddr) {
    let tcr = root_tcr::<C>();
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: ASID 1 is not in use. The high-address stack and exception
            // vectors are mapped by TTBR1.
            unsafe {
                core::arch::asm!(
                    "dsb ishst",
                    "msr ttbr0_el1, {base}",
                    "isb",
                    "msr tcr_el1, {tcr}",
                    "isb",
                    base = in(reg) mmu_value(pgd, 1),
                    tcr = in(reg) tcr,
                    options(nostack, preserves_flags),
                );
            }
        },
        _ => {
            let _ = (pgd, tcr);
            unreachable!()
        },
    }
}

/// Switch this core's TTBR1 via TTBR0 identity mapping, then disable and clear TTBR0 upon
/// returning to high address.
///
/// # Safety
///
/// Must make EL1 calls with exception masking. offset is the VA minus PA of the kernel image, and
/// TTBR0 permits execution of this function.
/// Pgd is a filled 4 KiB-aligned root table that covers high addresses, overriding the current
/// code, stack, and exception vectors.
#[moa_sec_macros::init]
pub(crate) unsafe fn install_kernel_mmu(pgd: PhysAddr, offset: u64) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use moa_boot::TCR_EPD1;

            // SAFETY: During pausing of high-address traversal, fetch only from identity mapping,
            // without using stack or high-address data.
            unsafe {
                core::arch::asm!(
                    "adr {addr}, 2f",
                    "sub {addr}, {addr}, {offset}",
                    "br {addr}",
                    "2:",
                    "dsb ishst",
                    "mrs {tcr}, tcr_el1",
                    "orr {tcr}, {tcr}, #{EPD1}",
                    "msr tcr_el1, {tcr}",
                    "isb",
                    "tlbi vmalle1",
                    "dsb nsh",
                    "isb",
                    "msr ttbr1_el1, {pgd}",
                    "isb",
                    "bic {tcr}, {tcr}, #{EPD1}",
                    "msr tcr_el1, {tcr}",
                    "isb",
                    "adr {addr}, 3f",
                    "add {addr}, {addr}, {offset}",
                    "br {addr}",
                    "3:",
                    // Taking a instruction from new TTBR1. First disable low-address traversal,
                    // then invalidate this core's cache of identity mapping.
                    "orr {tcr}, {tcr}, #{EPD0}",
                    "msr tcr_el1, {tcr}",
                    "isb",
                    "tlbi vmalle1",
                    "dsb nsh",
                    "msr ttbr0_el1, xzr",
                    "isb",
                    addr = out(reg) _,
                    tcr = out(reg) _,
                    offset = in(reg) offset,
                    pgd = in(reg) pgd.value(),
                    EPD0 = const TCR_EPD0,
                    EPD1 = const TCR_EPD1,
                    options(nostack, preserves_flags),
                );
            }
        },
        _ => {
            let _ = (pgd, offset);
            unreachable!()
        },
    }
}

/// Switch to the registered ASID and root table, then translate the user VA
/// within that address space.
pub(crate) unsafe fn switch_mmu(mmu: u64) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: The caller masks exceptions and keeps the page tables alive. Kernel code and
            // the stack stay mapped through TTBR1.
            unsafe { core::arch::asm!("msr ttbr0_el1, {}", "isb", in(reg) mmu, options(nostack)) };
        },
        _ => {
            let _ = mmu;
            unreachable!()
        },
    }
}

/// Publish the user page table entry just written by this core to the traverser. Execution context
/// is returned to EL0 synchronization.
pub(crate) fn pte_sync() {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            moa_barrier::inner_store_complete();
        },
        _ => unreachable!(),
    }
}

/// Zero out a 4 KiB-aligned regular memory page exclusively owned by this core.
pub(crate) unsafe fn clear_page(page: *mut u8) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use core::arch::asm;
            use core::ptr;

            use moa_sizes::Sizes;

            const DCZID_DZP: u64 = 1 << 4;
            const DCZID_BS_MASK: u64 = 0xf;

            let dczid: u64;
            // SAFETY: DCZID reports the clear-zero block size allowed for this core. DZP switches
            // to regular write.
            unsafe {
                asm!("mrs {}, dczid_el0", out(reg) dczid, options(nomem, nostack, preserves_flags));
            }
            let step = 4usize << (dczid & DCZID_BS_MASK);
            if dczid & DCZID_DZP == 0 && step <= usize::SZ_4K {
                // SAFETY: Page header is aligned to 4 KiB. Step size divides evenly by page size.
                // Two blocks are cleared per iteration, and each full-page block is cleared once.
                unsafe {
                    asm!(
                        "cmp {step}, #{PAGE_BYTES}",
                        "b.eq 3f",
                        "2:",
                        "dc zva, {page}",
                        "add {page}, {page}, {step}",
                        "3:",
                        "dc zva, {page}",
                        "add {page}, {page}, {step}",
                        "tst {page}, #{PAGE_MASK}",
                        "b.ne 2b",
                        page = inout(reg) page => _,
                        step = in(reg) step,
                        PAGE_BYTES = const usize::SZ_4K,
                        PAGE_MASK = const (usize::SZ_4K - 1),
                        options(nostack),
                    );
                }
            } else {
                // SAFETY: The caller guarantees that the entire page is writable.
                unsafe { ptr::write_bytes(page, 0, usize::SZ_4K) };
            }
        },
        _ => {
            let _ = page;
            unreachable!()
        },
    }
}
