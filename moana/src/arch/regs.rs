// SPDX-License-Identifier: Apache-2.0
//! 内核使用的 `AArch64` 系统寄存器和字段。

/// 将 `AArch64` 的 64 位字用作本机地址、下标或长度。
#[inline(always)]
pub(crate) const fn word_to_usize(word: u64) -> usize {
    usize::from_ne_bytes(word.to_ne_bytes())
}

/// `SPSR_EL1.SS` 控制返回用户态时的软件单步状态。
pub(super) const SPSR_SS: u64 = 1 << 21;

/// `ESR_EL1.EC` 位于第 31 至 26 位。
pub(super) const ESR_EC_SHIFT: u32 = 26;

cfg_select! {
    all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
        /// 置位后禁止通过 `TTBR0_EL1` 遍历页表。
        pub(super) const TCR_EPD0: u64 = 1 << 7;
        /// 置位后禁止通过 `TTBR1_EL1` 遍历页表。
        pub(super) const TCR_EPD1: u64 = 1 << 23;

        /// 来自较低异常级的数据中止。
        pub(super) const ESR_EC_LEL_DABT: u32 = 0x24;
        /// 来自较低异常级的指令中止。
        pub(super) const ESR_EC_LEL_IABT: u32 = 0x20;
        /// 来自较低异常级的 `AArch64` SVC。
        pub(super) const ESR_EC_LEL_SVC64: u32 = 0x15;
    }
    _ => {}
}

/// 定义内核在 EL1 读取本核系统寄存器的函数。
macro_rules! read_register {
    ($reg:ident, $vis:vis) => {
        #[inline]
        $vis fn $reg() -> u64 {
            cfg_select! {
                all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                    let value: u64;
                    // SAFETY: 内核在 EL1 读取本核的系统寄存器。
                    unsafe {
                        core::arch::asm!(
                            concat!("mrs {}, ", stringify!($reg)),
                            out(reg) value,
                            options(nomem, nostack, preserves_flags),
                        );
                    }
                    value
                }
                _ => unreachable!(),
            }
        }
    };
}

read_register!(id_aa64pfr0_el1, pub(super));
read_register!(id_aa64dfr0_el1, pub(super));
read_register!(id_aa64isar0_el1, pub(super));
read_register!(id_aa64mmfr0_el1, pub(super));
read_register!(midr_el1, pub(super));
read_register!(ctr_el0, pub(super));
read_register!(clidr_el1, pub(super));
read_register!(esr_el1, pub(super));
read_register!(far_el1, pub(super));
read_register!(cntvct_el0, pub(crate));

/// 仅在架构化 RAS `SError` 报告错误已纠正或尚未被消费时允许继续执行。
#[inline]
pub(super) fn serror_can_resume() -> bool {
    const EC_SERROR: u64 = 0x2f;
    const ISS_IDS: u64 = 1 << 24;
    const FSC_SERROR: u64 = 0x11;
    const AET_UNCONSUMED: u64 = 0b010;
    const AET_CORRECTED: u64 = 0b110;

    let esr = esr_el1();
    let ras = (id_aa64pfr0_el1() >> 28) & 0xf;
    let aet = (esr >> 10) & 7;
    matches!(ras, 1..=3)
        && (esr >> ESR_EC_SHIFT) & 0x3f == EC_SERROR
        && esr & ISS_IDS == 0
        && esr & 0x3f == FSC_SERROR
        && matches!(aet, AET_UNCONSUMED | AET_CORRECTED)
}

/// `ID_AA64PFR0_EL1` 报告的处理器能力。
pub(crate) struct Pfr0 {
    pub(crate) has_fp: bool,
    pub(crate) has_asimd: bool,
    pub(crate) has_gicv3: bool,
}

impl Pfr0 {
    #[inline]
    pub(crate) fn read() -> Self {
        let pfr0 = id_aa64pfr0_el1();
        Self {
            has_fp: matches!((pfr0 >> 16) & 0xf, 0 | 1),
            has_asimd: matches!((pfr0 >> 20) & 0xf, 0 | 1),
            has_gicv3: matches!((pfr0 >> 24) & 0xf, 1 | 3),
        }
    }
}

/// 本核的硬件断点槽和观察点槽数量。
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub(crate) struct DebugSlots {
    pub(crate) breakpoint_count: u8,
    pub(crate) watchpoint_count: u8,
}

impl DebugSlots {
    pub(crate) const NONE: Self = Self { breakpoint_count: 0, watchpoint_count: 0 };

    #[inline]
    pub(crate) const fn slot_count(self) -> usize {
        self.breakpoint_count as usize + self.watchpoint_count as usize
    }
}

/// 读取 `ID_AA64DFR0_EL1` 报告的本核硬件调试槽数。
#[moa_sec_macros::init]
pub(crate) fn read_debug_slots() -> DebugSlots {
    let dfr0 = id_aa64dfr0_el1();
    let debug_ver = dfr0 & 0xf;
    if debug_ver == 0 {
        return DebugSlots::NONE;
    }
    // BRPs 和 WRPs 分别编码为断点槽数减一和观察点槽数减一。
    DebugSlots {
        breakpoint_count: ((dfr0 >> 12) & 0xf) as u8 + 1,
        watchpoint_count: ((dfr0 >> 20) & 0xf) as u8 + 1,
    }
}

/// `ID_AA64ISAR0_EL1` 报告的指令集扩展。
pub(crate) struct Isar0 {
    pub(crate) has_crc32: bool,
    pub(crate) has_atomics: bool,
}

impl Isar0 {
    #[inline]
    pub(crate) fn read() -> Self {
        let isar0 = id_aa64isar0_el1();
        Self {
            has_crc32: (isar0 >> 16) & 0xf == 1,
            has_atomics: matches!((isar0 >> 20) & 0xf, 2 | 3),
        }
    }
}

/// 读取本核 `ID_AA64MMFR0_EL1.ASIDBits` 支持的位宽，保留编码返回 `None`。
#[inline]
pub(crate) fn asid_bits() -> Option<u8> {
    match (id_aa64mmfr0_el1() >> 4) & 0xf {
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
        let ctr = ctr_el0();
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
        let clidr = clidr_el1();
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
        self.raw & (1 << 29) != 0 && midr_el1() & MIDR_MODEL_MASK != MIDR_NEOVERSE_N1
    }

    /// L1 指令缓存是否按物理地址索引和标记。
    pub(crate) const fn icache_pipt(&self) -> bool {
        (self.raw >> 14) & 3 == 3
    }
}
