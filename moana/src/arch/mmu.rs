// SPDX-License-Identifier: Apache-2.0
//! 本核的地址翻译控制。

use moa_uapi::PhysAddr;

/// 经 TTBR0 恒等映射切换本核的 TTBR1，回到高地址后停用并清空 TTBR0。
///
/// # Safety
/// 须在屏蔽异常的 EL1 调用。offset 是内核镜像的 VA 减 PA，TTBR0 允许执行本函数。
/// pgd 是已填充的 4 KiB 对齐根表，在高地址覆盖当前代码、栈与异常向量。
#[moa_sec_macros::init]
pub(crate) unsafe fn install_ttbr1(pgd: PhysAddr, offset: u64) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use super::regs::{TCR_EPD0, TCR_EPD1};

            // SAFETY: 暂停高地址遍历期间仅在恒等映射中取指，不使用栈或高地址数据。
            unsafe {
                core::arch::asm!(
                    "adr {addr}, 2f",
                    "sub {addr}, {addr}, {offset}",
                    "br {addr}",
                    "2:",
                    "dsb ishst",
                    "mrs {tcr}, tcr_el1",
                    "orr {tcr}, {tcr}, #{EPD1}",
                    "msr tcr_el1, {tcr}",
                    "isb",
                    "tlbi vmalle1",
                    "dsb nsh",
                    "isb",
                    "msr ttbr1_el1, {pgd}",
                    "isb",
                    "bic {tcr}, {tcr}, #{EPD1}",
                    "msr tcr_el1, {tcr}",
                    "isb",
                    "adr {addr}, 3f",
                    "add {addr}, {addr}, {offset}",
                    "br {addr}",
                    "3:",
                    // 已在新 TTBR1 中取指。先禁止低地址遍历，再清除本核缓存的恒等映射。
                    "orr {tcr}, {tcr}, #{EPD0}",
                    "msr tcr_el1, {tcr}",
                    "isb",
                    "tlbi vmalle1",
                    "dsb nsh",
                    "msr ttbr0_el1, xzr",
                    "isb",
                    addr = out(reg) _,
                    tcr = out(reg) _,
                    offset = in(reg) offset,
                    pgd = in(reg) pgd.value(),
                    EPD0 = const TCR_EPD0,
                    EPD1 = const TCR_EPD1,
                    options(nostack, preserves_flags),
                );
            }
        }
        _ => {
            let _ = (pgd, offset);
            unreachable!()
        }
    }
}
