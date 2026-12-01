// SPDX-License-Identifier: Apache-2.0
//! 内核使用的 `AArch64` 系统寄存器和字段。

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
    ($reg:ident) => {
        #[inline]
        fn $reg() -> u64 {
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

read_register!(id_aa64pfr0_el1);
read_register!(id_aa64isar0_el1);
read_register!(id_aa64mmfr0_el1);
read_register!(ctr_el0);
read_register!(clidr_el1);
read_register!(esr_el1);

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
    idc: bool,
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
            idc: ctr & (1 << 28) != 0,
        }
    }

    /// 本核是否可以省略将数据缓存清理到 `PoU` 的操作。
    #[inline]
    pub(crate) fn effective_idc(&self) -> bool {
        if self.idc {
            return true;
        }
        let clidr = clidr_el1();
        let louis = (clidr >> 21) & 7;
        let loc = (clidr >> 24) & 7;
        let louu = (clidr >> 27) & 7;
        loc == 0 || (louis == 0 && louu == 0)
    }
}
