// SPDX-License-Identifier: Apache-2.0
//! 本核报告的硬件能力，用于验证内核启动配置。

use moa_boot::{KernelBootStatus, Result};
use moa_types::newtype;

use crate::arch::regs;
use crate::config::KernelConfig;

newtype! {
    /// `ID_AA64PFR0_EL1` 报告的处理器能力。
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

    const fn fp(self) -> u64 {
        (self.value() >> 16) & 0xf
    }

    const fn asimd(self) -> u64 {
        (self.value() >> 20) & 0xf
    }
}

newtype! {
    /// `ID_AA64ISAR0_EL1` 的指令集扩展字段。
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
    /// `ID_AA64ISAR1_EL1` 的指令集扩展字段。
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

/// 核验并开启本核的特权访问保护。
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
            // SAFETY: 本核已确认支持 PAN，启动期间在 EL1 屏蔽异常。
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
        }
        _ => unreachable!(),
    }
}

/// 核验并启用本核由固件管理的 Spectre v4 缓解。
pub(crate) fn check_ssbd<C: KernelConfig>() -> Result<()> {
    const SSBS_SHIFT: u32 = 4;

    if const { !C::CPU_CAP.has_mitigation_v4 } {
        return Ok(());
    }
    // 带架构 SSBS 的核心可以由操作系统管理，所需的状态维护与固件路径不同。
    if (regs::id_aa64pfr1_el1() >> SSBS_SHIFT) & 0xf != 0 {
        return Err(KernelBootStatus::CPU_CAP_MISMATCH);
    }
    // SAFETY: 本核没有架构 SSBS，且在 EL1 使用板型配置的固件通道。
    let enabled = unsafe { C::PSCI_CONDUIT.enable_firmware_ssbd() };
    enabled.then_some(()).ok_or(KernelBootStatus::CPU_CAP_MISMATCH)
}

/// 读取本核 `ID_AA64MMFR0_EL1.ASIDBits` 支持的位宽，保留编码返回 `None`。
#[inline]
pub(crate) fn asid_bits() -> Option<u8> {
    match (regs::id_aa64mmfr0_el1() >> 4) & 0xf {
        0 => Some(8),
        2 => Some(16),
        _ => None,
    }
}

/// `CTR_EL0` 报告的缓存维护粒度和一致性能力。
pub(crate) struct Ctr {
    pub(crate) iline_bytes: u32,
    pub(crate) dline_bytes: u32,
    /// CWG 为零表示硬件未提供写回粒度。
    pub(crate) writeback_granule_bytes: Option<usize>,
    raw: u64,
}

impl Ctr {
    #[inline]
    pub(crate) fn read() -> Self {
        let ctr = regs::ctr_el0();
        // IminLine、DminLine 和 CWG 以 4 字节为单位编码为以 2 为底的对数。
        let cwg = (ctr >> 24) & 0xf;
        Self {
            iline_bytes: 4 << (ctr & 0xf),
            dline_bytes: 4 << ((ctr >> 16) & 0xf),
            writeback_granule_bytes: if cwg == 0 { None } else { Some(4 << cwg) },
            raw: ctr,
        }
    }

    /// 本核是否可以省略将数据缓存清理到 `PoU` 的操作。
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

    /// 核验本核 DIC，排除报告 DIC 的 Neoverse-N1（勘误 1542419）。
    #[inline]
    pub(crate) fn supports_dic(&self) -> bool {
        const MIDR_MODEL_MASK: u64 = 0xff0f_fff0;
        const MIDR_NEOVERSE_N1: u64 = 0x410f_d0c0;
        self.raw & (1 << 29) != 0 && regs::midr_el1() & MIDR_MODEL_MASK != MIDR_NEOVERSE_N1
    }

    /// L1 指令缓存是否按物理地址索引和标记。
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
