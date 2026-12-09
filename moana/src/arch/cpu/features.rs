// SPDX-License-Identifier: Apache-2.0
//! 本核报告的硬件能力，用于验证内核启动配置。

use crate::arch::regs;

/// `ID_AA64PFR0_EL1` 报告的处理器能力。
pub(crate) struct Pfr0 {
    pub(crate) has_fp: bool,
    pub(crate) has_asimd: bool,
    pub(crate) has_gicv3: bool,
}

impl Pfr0 {
    #[inline]
    pub(crate) fn read() -> Self {
        let pfr0 = regs::id_aa64pfr0_el1();
        Self {
            has_fp: matches!((pfr0 >> 16) & 0xf, 0 | 1),
            has_asimd: matches!((pfr0 >> 20) & 0xf, 0 | 1),
            has_gicv3: matches!((pfr0 >> 24) & 0xf, 1 | 3),
        }
    }
}

/// `ID_AA64ISAR0_EL1` 报告的指令集扩展。
pub(crate) struct Isar0 {
    pub(crate) has_crc32: bool,
    pub(crate) has_atomics: bool,
    pub(crate) has_tlb_range: bool,
}

impl Isar0 {
    #[inline]
    pub(crate) fn read() -> Self {
        const TLB_SHIFT: u32 = 56;
        const TLB_RANGE: u64 = 2;
        let isar0 = regs::id_aa64isar0_el1();
        Self {
            has_crc32: (isar0 >> 16) & 0xf == 1,
            has_atomics: matches!((isar0 >> 20) & 0xf, 2 | 3),
            has_tlb_range: (isar0 >> TLB_SHIFT) & 0xf == TLB_RANGE,
        }
    }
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
