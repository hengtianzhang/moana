// SPDX-License-Identifier: Apache-2.0
//! Maintain user mapping for data and instruction caches.

use moa_align::align_down;
use moa_boot::Result;
use moa_uapi::FrameOp;

use crate::config::KernelConfig;

/// Allow user space to maintain cache by virtual address and read cache maintenance stride.
#[moa_sec_macros::init]
pub(crate) fn check_user_cache_maintenance() -> Result<()> {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use moa_boot::KernelBootStatus;

            use crate::arch::regs;

            const SCTLR_UCT: u64 = 1 << 15;
            const SCTLR_UCI: u64 = 1 << 26;
            const USER_CACHE_ACCESS: u64 = SCTLR_UCT | SCTLR_UCI;

            let control = regs::sctlr_el1() | USER_CACHE_ACCESS;
            // SAFETY: This core masks exceptions at EL1, has not yet executed user threads, and all
            // other control bits remain unchanged.
            unsafe {
                core::arch::asm!("msr sctlr_el1, {}", in(reg) control,
                    options(nostack, preserves_flags));
            }
            moa_barrier::context_sync();
            (regs::sctlr_el1() & USER_CACHE_ACCESS == USER_CACHE_ACCESS)
                .then_some(())
                .ok_or(KernelBootStatus::CPU_CAP_MISMATCH)
        },
        _ => unreachable!(),
    }
}

/// Determine whether cache maintenance is performed for a cache line based on
/// user virtual address access.
#[inline]
pub(crate) const fn cache_uses_va<C: KernelConfig>(operation: FrameOp) -> bool {
    !(matches!(operation, FrameOp::UnifyInstruction)
        && C::CPU_CAP.has_cache_idc
        && C::CPU_CAP.has_cache_dic)
}

/// Compute the boundaries for the next batch, targeting at most 64 maintenance instructions.
/// When an aligned unit requires more instructions, process one aligned unit per batch.
#[inline]
pub(crate) fn cache_batch_end<C: KernelConfig>(operation: FrameOp, start: u64, end: u64) -> u64 {
    const OPERATIONS: u64 = 64;
    let data_step = u64::from(C::DCACHE_MAINTENANCE_STEP_BYTES);
    let data_line = u64::from(C::DCACHE_LINE_BYTES);
    let instruction_step = u64::from(C::ICACHE_MAINTENANCE_STEP_BYTES);
    let instruction_line = u64::from(C::ICACHE_LINE_BYTES);
    let (alignment, bytes) = match operation {
        FrameOp::InvalidateData => (data_line, OPERATIONS * data_step),
        FrameOp::UnifyInstruction if C::CPU_CAP.has_cache_idc => {
            (instruction_line, OPERATIONS * instruction_step)
        },
        FrameOp::UnifyInstruction if !C::CPU_CAP.has_cache_dic => {
            let alignment = data_line.max(instruction_line);
            (alignment, (OPERATIONS / 2) * data_step.min(instruction_step))
        },
        _ => (data_step, OPERATIONS * data_step),
    };
    let span = align_down(bytes, alignment).max(alignment);
    (align_down(start, alignment) + span).min(end)
}

/// Write data back to the consistency point and wait for the device to observe
/// the result before returning.
pub(crate) unsafe fn clean_data<C: KernelConfig, const SINGLE_LINE: bool>(start: u64, end: u64) {
    for_each_line::<SINGLE_LINE>(start, end, u64::from(C::DCACHE_MAINTENANCE_STEP_BYTES), |va| {
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                // SAFETY: The caller guarantees the entire mapping is valid, and the instruction
                // uses only segment-relative virtual addresses.
                unsafe {
                    core::arch::asm!("dc cvac, {}", in(reg) va, options(nostack, preserves_flags));
                };
            },
            _ => {
                let _ = va;
                unreachable!()
            },
        }
    });
    moa_barrier::system_complete();
}

/// Invalidate cache copies to bring data to a consistency point, retaining dirty data outside the
/// range of head and tail row requests.
pub(crate) unsafe fn invalidate_data<C: KernelConfig, const SINGLE_LINE: bool>(
    start: u64,
    end: u64,
) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use core::arch::asm;

            use moa_align::align_up;

            let line = u64::from(C::DCACHE_LINE_BYTES);
            if SINGLE_LINE {
                // SAFETY: The range has been validated and accesses at
                // most one hardware cache line.
                unsafe {
                    if end - start == line {
                        asm!("dc ivac, {}", in(reg) start, options(nostack, preserves_flags));
                    } else {
                        asm!("dc civac, {}", in(reg) start, options(nostack, preserves_flags));
                    }
                }
                moa_barrier::system_complete();
                return;
            }
            let first = align_up(start, line);
            let tail = align_down(end, line);
            // SAFETY: Caller has verified the mapping is writable. Boundaries are determined by
            // hardware row boundaries, and full rows are traversed according to board-type stride.
            unsafe {
                if start < first {
                    asm!("dc civac, {}", in(reg) start, options(nostack, preserves_flags));
                }
                for_each_line::<false>(
                    first,
                    tail,
                    u64::from(C::DCACHE_MAINTENANCE_STEP_BYTES),
                    |va| {
                        asm!("dc ivac, {}", in(reg) va, options(nostack, preserves_flags));
                    },
                );
                if tail < end && first <= tail {
                    asm!("dc civac, {}", in(reg) tail, options(nostack, preserves_flags));
                }
            }
            moa_barrier::system_complete();
        },
        _ => {
            let _ = (start, end, C::DCACHE_LINE_BYTES);
            unreachable!()
        },
    }
}

/// Write data back to the consistency point and invalidate cache copies.
pub(crate) unsafe fn clean_invalidate_data<C: KernelConfig, const SINGLE_LINE: bool>(
    start: u64,
    end: u64,
) {
    for_each_line::<SINGLE_LINE>(start, end, u64::from(C::DCACHE_MAINTENANCE_STEP_BYTES), |va| {
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                // SAFETY: The caller has verified the full-page mapping in the current TTBR0. The
                // instruction only uses VA within the segment.
                unsafe {
                    core::arch::asm!("dc civac, {}", in(reg) va, options(nostack, preserves_flags));
                };
            },
            _ => {
                let _ = va;
                unreachable!()
            },
        }
    });
    moa_barrier::system_complete();
}

/// Synchronize code to a common point, so that this core can later fetch the modified instructions
/// via the target user VA.
pub(crate) unsafe fn unify_instruction<C: KernelConfig, const SINGLE_LINE: bool>(
    start: u64,
    end: u64,
) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use core::arch::asm;

            // SAFETY: When line-by-line maintenance is required, the caller has installed and
            // validated the target user mapping.
            unsafe {
                if C::CPU_CAP.has_cache_idc {
                    moa_barrier::inner_store_complete();
                } else {
                    for_each_line::<SINGLE_LINE>(
                        start,
                        end,
                        u64::from(C::DCACHE_MAINTENANCE_STEP_BYTES),
                        |va| {
                            asm!("dc cvau, {}", in(reg) va, options(nostack, preserves_flags));
                        },
                    );
                    asm!("dsb ish", options(nostack, preserves_flags));
                }
                if !C::CPU_CAP.has_cache_dic {
                    let step = u64::from(C::ICACHE_MAINTENANCE_STEP_BYTES);
                    let invalidate = |va: u64| {
                        asm!("ic ivau, {}", in(reg) va, options(nostack, preserves_flags));
                    };
                    if SINGLE_LINE
                        && (C::DCACHE_MAINTENANCE_STEP_BYTES <= C::ICACHE_MAINTENANCE_STEP_BYTES
                            || (start ^ (end - 1)) < step)
                    {
                        invalidate(start);
                    } else {
                        for_each_line::<false>(start, end, step, invalidate);
                    }
                    asm!("dsb ish", options(nostack, preserves_flags));
                }
            }
            moa_barrier::context_sync();
        },
        _ => {
            let _ = (start, end, C::CPU_CAP);
            unreachable!()
        },
    }
}

/// Each stride interval accesses a single segment address, with the start point possibly located at
/// the midpoint of the first row.
#[inline(always)]
fn for_each_line<const SINGLE_LINE: bool>(
    start: u64,
    end: u64,
    step: u64,
    mut operation: impl FnMut(u64),
) {
    if SINGLE_LINE {
        operation(start);
    } else if start < end {
        operation(start);
        let mut va = align_down(start, step) + step;
        while va < end {
            operation(va);
            va += step;
        }
    }
}
