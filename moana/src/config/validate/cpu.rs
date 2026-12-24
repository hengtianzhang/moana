// SPDX-License-Identifier: Apache-2.0
//! CPU capability validation and user counter initialization at core startup.

use moa_boot::{KernelBootStatus, Result};

use crate::arch::{
    Ctr, Isar0, Isar1, Pfr0, asid_bits, check_pan, check_pmu, check_ssbd,
    check_user_cache_maintenance, check_user_counter,
};
use crate::config::KernelConfig;
use crate::kernel::KERNEL;

#[moa_sec_macros::init]
pub(super) fn check<C: KernelConfig>() -> Result<()> {
    let pfr0 = Pfr0::read();
    check_fp_asimd_and_gicv3_interface::<C>(pfr0)?;
    check_ras::<C>(pfr0)?;
    // SAFETY: The caller guarantees that this core exclusively holds the
    // errata state during startup.
    unsafe { KERNEL.fake_lock() }.errata.check_branch_mitigation::<C>(pfr0)?;

    check_instruction_set_extensions::<C>()?;
    check_asid_bits::<C>()?;

    let ctr = Ctr::read();
    check_cache_geometry::<C>(&ctr)?;
    check_dma_cache_alignment::<C>(&ctr)?;
    check_cache_coherency::<C>(&ctr)?;

    check_pan::<C>()?;
    check_pmu::<C>()?;
    check_ssbd::<C>()?;
    check_user_cache_maintenance()?;
    check_user_counter::<C>()
}

#[inline(always)]
fn check_fp_asimd_and_gicv3_interface<C: KernelConfig>(pfr0: Pfr0) -> Result<()> {
    // User ABI requires basic FP and ASIMD.
    let valid = pfr0.has_fp()
        && pfr0.has_asimd()
        && (!C::CPU_CAP.has_fphp || pfr0.has_fphp())
        && (!C::CPU_CAP.has_asimdhp || pfr0.has_asimdhp())
        && (!C::CPU_CAP.has_gicv3 || pfr0.has_gicv3());
    valid.then_some(()).ok_or(KernelBootStatus::CPU_CAP_MISMATCH)
}

#[inline(always)]
fn check_ras<C: KernelConfig>(pfr0: Pfr0) -> Result<()> {
    let valid = !C::CPU_CAP.has_ras || pfr0.has_ras();
    valid.then_some(()).ok_or(KernelBootStatus::CPU_CAP_MISMATCH)
}

#[inline(always)]
fn check_instruction_set_extensions<C: KernelConfig>() -> Result<()> {
    if C::CPU_CAP.has_aes
        || C::CPU_CAP.has_asimddp
        || C::CPU_CAP.has_asimdrdm
        || C::CPU_CAP.has_crc32
        || C::CPU_CAP.has_atomics
        || C::CPU_CAP.has_pmull
        || C::CPU_CAP.has_sha1
        || C::CPU_CAP.has_sha2
        || C::CPU_CAP.has_tlb_range
    {
        let isar0 = Isar0::read();
        let valid = (!C::CPU_CAP.has_aes || isar0.has_aes())
            && (!C::CPU_CAP.has_asimddp || isar0.has_asimddp())
            && (!C::CPU_CAP.has_asimdrdm || isar0.has_asimdrdm())
            && (!C::CPU_CAP.has_crc32 || isar0.has_crc32())
            && (!C::CPU_CAP.has_atomics || isar0.has_atomics())
            && (!C::CPU_CAP.has_pmull || isar0.has_pmull())
            && (!C::CPU_CAP.has_sha1 || isar0.has_sha1())
            && (!C::CPU_CAP.has_sha2 || isar0.has_sha2())
            && (!C::CPU_CAP.has_tlb_range || isar0.has_tlb_range());
        if !valid {
            return Err(KernelBootStatus::CPU_CAP_MISMATCH);
        }
    }
    if C::CPU_CAP.has_lrcpc || C::CPU_CAP.has_dcpop {
        let isar1 = Isar1::read();
        if (C::CPU_CAP.has_lrcpc && !isar1.has_lrcpc())
            || (C::CPU_CAP.has_dcpop && !isar1.has_dcpop())
        {
            return Err(KernelBootStatus::CPU_CAP_MISMATCH);
        }
    }
    Ok(())
}

#[inline(always)]
fn check_asid_bits<C: KernelConfig>() -> Result<()> {
    let valid = asid_bits().is_some_and(|bits| C::ASID_BITS <= bits);
    valid.then_some(()).ok_or(KernelBootStatus::CPU_CAP_MISMATCH)
}

#[inline(always)]
fn check_cache_geometry<C: KernelConfig>(ctr: &Ctr) -> Result<()> {
    let valid = C::ICACHE_LINE_BYTES == ctr.iline_bytes
        && C::DCACHE_LINE_BYTES == ctr.dline_bytes
        && C::ICACHE_PIPT == ctr.icache_pipt();
    valid.then_some(()).ok_or(KernelBootStatus::CPU_CAP_MISMATCH)
}

#[inline(always)]
fn check_dma_cache_alignment<C: KernelConfig>(ctr: &Ctr) -> Result<()> {
    let valid = C::DMA_CACHE_ALIGNMENT == 0
        || (C::DMA_CACHE_ALIGNMENT >= ctr.dline_bytes as usize
            && ctr.writeback_granule_bytes.is_none_or(|bytes| C::DMA_CACHE_ALIGNMENT >= bytes));
    valid.then_some(()).ok_or(KernelBootStatus::CPU_CAP_MISMATCH)
}

#[inline(always)]
fn check_cache_coherency<C: KernelConfig>(ctr: &Ctr) -> Result<()> {
    let valid = (!C::CPU_CAP.has_cache_idc || ctr.effective_idc())
        && (!C::CPU_CAP.has_cache_dic || ctr.supports_dic());
    valid.then_some(()).ok_or(KernelBootStatus::CPU_CAP_MISMATCH)
}
