// SPDX-License-Identifier: Apache-2.0
//! 异常综合寄存器与返回状态。

use crate::arch::{Pfr0, regs};

/// `SPSR_EL1` 中保存的条件标志。
pub(super) const SPSR_NZCV: u64 = 0xf000_0000;
/// `SPSR_EL1.SS` 控制返回用户态时的软件单步状态。
pub(super) const SPSR_SS: u64 = 1 << 21;

/// `ESR_EL1.EC` 位于第 31 至 26 位。
pub(super) const ESR_EC_SHIFT: u32 = 26;

/// 浮点或高级 SIMD 访问陷入。
pub(super) const ESR_EC_FP_ASIMD: u64 = 0x07;

/// 来自较低异常级的数据中止。
pub(super) const ESR_EC_LEL_DABT: u64 = 0x24;
/// 来自较低异常级的指令中止。
pub(super) const ESR_EC_LEL_IABT: u64 = 0x20;
/// 指令地址对齐异常。
pub(super) const ESR_EC_PC_ALIGN: u64 = 0x22;

cfg_select! {
    all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
        /// 来自较低异常级的 `AArch64` SVC。
        pub(super) const ESR_EC_LEL_SVC64: u32 = 0x15;
    },
    _ => {},
}

/// 仅在架构化 RAS `SError` 报告错误已纠正或尚未被消费时允许继续执行。
#[inline]
pub(super) fn serror_can_resume() -> bool {
    const EC_SERROR: u64 = 0x2f;
    const ISS_IDS: u64 = 1 << 24;
    const FSC_SERROR: u64 = 0x11;
    const AET_UNCONSUMED: u64 = 0b010;
    const AET_CORRECTED: u64 = 0b110;

    let esr = regs::esr_el1();
    let aet = (esr >> 10) & 7;
    Pfr0::read().has_ras()
        && (esr >> ESR_EC_SHIFT) & 0x3f == EC_SERROR
        && esr & ISS_IDS == 0
        && esr & 0x3f == FSC_SERROR
        && matches!(aet, AET_UNCONSUMED | AET_CORRECTED)
}
