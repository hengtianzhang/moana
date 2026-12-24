// SPDX-License-Identifier: Apache-2.0
//! TLB miss handling for this core.

use crate::config::KernelConfig;

/// Invalidate the address translation in this core's cache for the given ASID.
#[inline(always)]
pub(crate) unsafe fn tlb_invalidate_asid(asid: u16) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: The caller has submitted page table modifications for this ASID. This core
            // performs exclusive writes.
            unsafe {
                core::arch::asm!("dsb ishst", "tlbi aside1, {asid}", "dsb ish", "isb",
                    asid = in(reg) u64::from(asid) << 48, options(nostack));
            }
        },
        _ => {
            let _ = asid;
            unreachable!()
        },
    }
}

/// Fail a batch of this core ASID, with a single write publish and invalidate completion barrier.
#[inline]
pub(crate) unsafe fn tlb_invalidate_asids(asids: &mut impl Iterator<Item = u16>) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use core::arch::asm;

            let Some(mut asid) = asids.next() else { return };
            moa_barrier::inner_store_complete();
            loop {
                // SAFETY: All identifiers belong to this core. Prior reuse requires uniform waiting
                // for invalidation completion.
                unsafe { asm!("tlbi aside1, {}", in(reg) u64::from(asid) << 48, options(nostack)) };
                let Some(next) = asids.next() else { break };
                asid = next;
            }
            // SAFETY: Wait for all this core failure handling to complete, then proceed with
            // context synchronization.
            unsafe { asm!("dsb ish", "isb", options(nostack)) };
        },
        _ => {
            let _ = asids;
            unreachable!()
        },
    }
}

/// Invalidate this core's translation for one user page or block. The VA is aligned to the
/// granularity of the leaf descriptor.
#[inline(always)]
pub(crate) unsafe fn tlb_invalidate_leaf(asid: u16, address: u64) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            let operand = (u64::from(asid) << 48) | (address >> 12);
            // SAFETY: VA belongs to the 48-bit TTBR0 space, and the caller has cleared the
            // corresponding leaf descriptor.
            unsafe {
                core::arch::asm!("dsb ishst", "tlbi vale1, {operand}", "dsb ish", "isb",
                    operand = in(reg) operand, options(nostack));
            }
        },
        _ => {
            let _ = (asid, address);
            unreachable!()
        },
    }
}

/// Eviction of subtree and page table traversal caching.
#[inline]
pub(crate) unsafe fn tlb_invalidate_table<C: KernelConfig>(asid: u16, address: u64, bits: u32) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use moa_boot::{PAGE_SIZE, PMD_SIZE, PUD_SIZE};

            const PMD_BITS: u32 = PMD_SIZE.ilog2();
            const PUD_BITS: u32 = PUD_SIZE.ilog2();
            const RANGE_TG_4K: u64 = 1 << 46;
            const RANGE_SCALE_SHIFT: u32 = 44;
            const RANGE_NUM_SHIFT: u32 = 39;
            if const { C::CPU_CAP.has_tlb_range } {
                let fields = match bits {
                    // 512 pages = 8 × 64, 262144 pages = 4 × 65536.
                    PMD_BITS => Some((1 << RANGE_SCALE_SHIFT) | (7 << RANGE_NUM_SHIFT)),
                    PUD_BITS => Some((3 << RANGE_SCALE_SHIFT) | (3 << RANGE_NUM_SHIFT)),
                    _ => None,
                };
                if let Some(fields) = fields {
                    let start = moa_align::align_down(address, 1 << bits);
                    let operand =
                        (u64::from(asid) << 48) | RANGE_TG_4K | fields | (start / PAGE_SIZE);
                    // SAFETY: Boot validated RANGE. TTL is zero, expiration invalidates the entire
                    // subtree and traversal cache.
                    unsafe {
                        core::arch::asm!(".arch_extension tlb-rmi", "dsb ishst", "tlbi rvae1, {}",
                            "dsb ish", "isb", in(reg) operand, options(nostack));
                    }
                    return;
                }
            }
            // SAFETY: The caller has disconnected the subtree, invalidating this core's entire ASID
            // covering that subtree.
            unsafe { tlb_invalidate_asid(asid) };
        },
        _ => {
            let _ = (C::CPU_CAP.has_tlb_range, asid, address, bits);
            unreachable!()
        },
    }
}
