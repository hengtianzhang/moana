// SPDX-License-Identifier: Apache-2.0
//! 本核启动时核对的 CPU 能力。

use moa_boot::{KernelBootStatus, Result};

use crate::arch::{Ctr, Isar0, Pfr0, asid_bits};
use crate::config::KernelConfig;

#[moa_sec_macros::init]
pub(super) fn check<C: KernelConfig>() -> Result<()> {
    let mismatch = Err(KernelBootStatus::CPU_CAP_MISMATCH);
    let pfr0 = Pfr0::read();
    // 用户 ABI 要求基础 FP 和 ASIMD。
    if !pfr0.has_fp || !pfr0.has_asimd || (C::CPU_CAP.has_gicv3 && !pfr0.has_gicv3) {
        return mismatch;
    }

    if C::CPU_CAP.has_crc32 || C::CPU_CAP.has_atomics || C::CPU_CAP.has_tlb_range {
        let isar0 = Isar0::read();
        if (C::CPU_CAP.has_crc32 && !isar0.has_crc32)
            || (C::CPU_CAP.has_atomics && !isar0.has_atomics)
            || (C::CPU_CAP.has_tlb_range && !isar0.has_tlb_range)
        {
            return mismatch;
        }
    }

    if asid_bits().is_none_or(|bits| C::ASID_BITS > bits) {
        return mismatch;
    }

    let ctr = Ctr::read();
    if C::ICACHE_LINE_BYTES != ctr.iline_bytes
        || C::DCACHE_LINE_BYTES != ctr.dline_bytes
        || C::ICACHE_PIPT != ctr.icache_pipt()
    {
        return mismatch;
    }

    if C::DMA_CACHE_ALIGNMENT != 0
        && (C::DMA_CACHE_ALIGNMENT < ctr.dline_bytes as usize
            || ctr.writeback_granule_bytes.is_some_and(|bytes| C::DMA_CACHE_ALIGNMENT < bytes))
    {
        return mismatch;
    }

    if (C::CPU_CAP.has_cache_idc && !ctr.effective_idc())
        || (C::CPU_CAP.has_cache_dic && !ctr.supports_dic())
    {
        return mismatch;
    }
    Ok(())
}
