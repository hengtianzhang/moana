// SPDX-License-Identifier: Apache-2.0
//! This core reports the hardware capability for kernel boot configuration validation.

use moa_boot::{KernelBootStatus, Result};
use moa_types::newtype;

use crate::arch::regs;
use crate::config::KernelConfig;

newtype! {
    /// The processor capability reported in `ID_AA64PFR0_EL1`.
    pub(crate) struct Pfr0(u64);
}

impl Pfr0 {
    #[inline]
    pub(crate) fn read() -> Self {
        Self::from(regs::id_aa64pfr0_el1())
    }

    pub(crate) const fn has_fp(self) -> bool {
        matches!(self.fp(), 0 | 1)
    }

    pub(crate) const fn has_fphp(self) -> bool {
        self.fp() == 1
    }

    pub(crate) const fn has_asimd(self) -> bool {
        matches!(self.asimd(), 0 | 1)
    }

    pub(crate) const fn has_asimdhp(self) -> bool {
        self.asimd() == 1
    }

    pub(crate) const fn has_gicv3(self) -> bool {
        matches!((self.value() >> 24) & 0xf, 1 | 3)
    }

    pub(crate) const fn has_ras(self) -> bool {
        matches!((self.value() >> 28) & 0xf, 1..=3)
    }

    pub(crate) const fn has_csv2(self) -> bool {
        matches!((self.value() >> 56) & 0xf, 1..=3)
    }

    const fn fp(self) -> u64 {
        (self.value() >> 16) & 0xf
    }

    const fn asimd(self) -> u64 {
        (self.value() >> 20) & 0xf
    }
}

newtype! {
    /// Instruction set extension fields in the `ID_AA64ISAR0_EL1` register.
    pub(crate) struct Isar0(u64);
}

impl Isar0 {
    const AES_SHIFT: u32 = 4;
    const SHA1_SHIFT: u32 = 8;
    const SHA2_SHIFT: u32 = 12;
    const CRC32_SHIFT: u32 = 16;
    const ATOMICS_SHIFT: u32 = 20;
    const RDM_SHIFT: u32 = 28;
    const DP_SHIFT: u32 = 44;
    const TLB_SHIFT: u32 = 56;

    const AES: u64 = 1;
    const AES_PMULL: u64 = 2;
    const SHA256: u64 = 1;
    const SHA256_SHA512: u64 = 2;
    const TLB_RANGE: u64 = 2;

    #[inline]
    pub(crate) fn read() -> Self {
        Self::from(regs::id_aa64isar0_el1())
    }

    pub(crate) const fn has_aes(self) -> bool {
        matches!(self.field(Self::AES_SHIFT), Self::AES | Self::AES_PMULL)
    }

    pub(crate) const fn has_pmull(self) -> bool {
        self.field(Self::AES_SHIFT) == Self::AES_PMULL
    }

    pub(crate) const fn has_sha1(self) -> bool {
        self.field(Self::SHA1_SHIFT) == 1
    }

    pub(crate) const fn has_sha2(self) -> bool {
        matches!(self.field(Self::SHA2_SHIFT), Self::SHA256 | Self::SHA256_SHA512)
    }

    pub(crate) const fn has_crc32(self) -> bool {
        self.field(Self::CRC32_SHIFT) == 1
    }

    pub(crate) const fn has_atomics(self) -> bool {
        matches!(self.field(Self::ATOMICS_SHIFT), 2 | 3)
    }

    pub(crate) const fn has_asimdrdm(self) -> bool {
        self.field(Self::RDM_SHIFT) == 1
    }

    pub(crate) const fn has_asimddp(self) -> bool {
        self.field(Self::DP_SHIFT) == 1
    }

    pub(crate) const fn has_tlb_range(self) -> bool {
        self.field(Self::TLB_SHIFT) == Self::TLB_RANGE
    }

    const fn field(self, shift: u32) -> u64 {
        (self.value() >> shift) & 0xf
    }
}

newtype! {
    /// Instruction set extension fields in the `ID_AA64ISAR1_EL1` register.
    pub(crate) struct Isar1(u64);
}

impl Isar1 {
    const LRCPC_SHIFT: u32 = 20;

    #[inline]
    pub(crate) fn read() -> Self {
        Self::from(regs::id_aa64isar1_el1())
    }

    pub(crate) const fn has_lrcpc(self) -> bool {
        matches!((self.value() >> Self::LRCPC_SHIFT) & 0xf, 1..=3)
    }

    pub(crate) const fn has_dcpop(self) -> bool {
        matches!(self.value() & 0xf, 1 | 2)
    }
}

/// Validate and enable privilege access protection for this core.
#[moa_sec_macros::init]
pub(crate) fn check_pan<C: KernelConfig>() -> Result<()> {
    const PAN_SHIFT: u32 = 20;

    if const { !C::CPU_CAP.has_pan } {
        return Ok(());
    }
    if !matches!((regs::id_aa64mmfr1_el1() >> PAN_SHIFT) & 0xf, 1..=3) {
        return Err(KernelBootStatus::CPU_CAP_MISMATCH);
    }
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: This core has been confirmed to support PAN. Exceptions are
            // masked during startup in EL1.
            unsafe {
                core::arch::asm!(
                    ".arch_extension pan",
                    "msr sctlr_el1, {control}",
                    "msr pan, #1",
                    control = in(reg) regs::sctlr_el1() & !moa_boot::SCTLR_EL1_SPAN,
                    options(nostack, preserves_flags),
                );
            }
            moa_barrier::context_sync();
            Ok(())
        },
        _ => unreachable!(),
    }
}

/// Read the ASID width from this core's `ID_AA64MMFR0_EL1.ASIDBits`.
/// Reserved encodings return `None`.
#[inline]
pub(crate) fn asid_bits() -> Option<u8> {
    match (regs::id_aa64mmfr0_el1() >> 4) & 0xf {
        0 => Some(8),
        2 => Some(16),
        _ => None,
    }
}

/// The cache maintenance granularity and coherence capability reported by `CTR_EL0`.
pub(crate) struct Ctr {
    pub(crate) iline_bytes: u32,
    pub(crate) dline_bytes: u32,
    /// CWG zero indicates the hardware does not provide write-back granularity.
    pub(crate) writeback_granule_bytes: Option<usize>,
    raw: u64,
}

impl Ctr {
    #[inline]
    pub(crate) fn read() -> Self {
        let ctr = regs::ctr_el0();
        // IMinLine, DminLine, and CWG are encoded in 4-byte units as base-2 logarithms.
        let cwg = (ctr >> 24) & 0xf;
        Self {
            iline_bytes: 4 << (ctr & 0xf),
            dline_bytes: 4 << ((ctr >> 16) & 0xf),
            writeback_granule_bytes: if cwg == 0 { None } else { Some(4 << cwg) },
            raw: ctr,
        }
    }

    /// Can the core omit the operation of clearing data cache to `PoU`?
    #[inline]
    pub(crate) fn effective_idc(&self) -> bool {
        if self.raw & (1 << 28) != 0 {
            return true;
        }
        let clidr = regs::clidr_el1();
        let louis = (clidr >> 21) & 7;
        let loc = (clidr >> 24) & 7;
        let louu = (clidr >> 27) & 7;
        loc == 0 || (louis == 0 && louu == 0)
    }

    /// Verify this core DIC, excluding the Neoverse-N1 (errata 1542419) in the report.
    #[inline]
    pub(crate) fn supports_dic(&self) -> bool {
        const MIDR_MODEL_MASK: u64 = 0xff0f_fff0;
        const MIDR_NEOVERSE_N1: u64 = 0x410f_d0c0;
        self.raw & (1 << 29) != 0 && regs::midr_el1() & MIDR_MODEL_MASK != MIDR_NEOVERSE_N1
    }

    /// Does the L1 instruction cache index and tag based on physical addresses?
    pub(crate) const fn icache_pipt(&self) -> bool {
        (self.raw >> 14) & 3 == 3
    }
}

#[cfg(test)]
mod tests {
    use super::{Isar0, Isar1, Pfr0};

    #[test]
    fn scalar_and_vector_half_precision_follow_their_own_fields() {
        for (fp, asimd, expected) in [
            (0, 0, (false, false)),
            (1, 0, (true, false)),
            (0, 1, (false, true)),
            (1, 1, (true, true)),
            (0xf, 1, (false, true)),
            (1, 0xf, (true, false)),
        ] {
            let pfr0 = Pfr0::from((fp << 16) | (asimd << 20));
            assert_eq!(pfr0.has_fp(), fp != 0xf);
            assert_eq!(pfr0.has_asimd(), asimd != 0xf);
            assert_eq!((pfr0.has_fphp(), pfr0.has_asimdhp()), expected);
        }
    }

    #[test]
    fn sha_extensions_follow_their_own_fields() {
        for (sha1, sha2, expected) in [
            (0, 0, (false, false)),
            (1, 0, (true, false)),
            (0, 1, (false, true)),
            (1, 2, (true, true)),
            (2, 3, (false, false)),
        ] {
            let isar0 = Isar0::from((sha1 << Isar0::SHA1_SHIFT) | (sha2 << Isar0::SHA2_SHIFT));
            assert_eq!((isar0.has_sha1(), isar0.has_sha2()), expected);
        }
    }

    #[test]
    fn rdm_and_dot_product_follow_their_own_fields() {
        for (rdm, dp, expected) in [
            (0, 0, (false, false)),
            (1, 0, (true, false)),
            (0, 1, (false, true)),
            (1, 1, (true, true)),
            (2, 2, (false, false)),
        ] {
            let isar0 = Isar0::from((rdm << Isar0::RDM_SHIFT) | (dp << Isar0::DP_SHIFT));
            assert_eq!((isar0.has_asimdrdm(), isar0.has_asimddp()), expected);
        }
    }

    #[test]
    fn lrcpc_accepts_each_defined_level() {
        for level in 0..=0xf {
            let isar1 = Isar1::from(level << Isar1::LRCPC_SHIFT);
            assert_eq!(isar1.has_lrcpc(), (1..=3).contains(&level));
        }
    }

    #[test]
    fn dcpop_accepts_dpb_and_dpb2() {
        for level in 0..=0xf {
            let isar1 = Isar1::from(level | (1 << Isar1::LRCPC_SHIFT));
            assert_eq!(isar1.has_dcpop(), matches!(level, 1 | 2));
        }
    }
}
