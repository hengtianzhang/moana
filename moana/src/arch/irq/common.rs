// SPDX-License-Identifier: Apache-2.0
//! `GICv2` 和 `GICv3` 共用的寄存器偏移及访问操作。

use moa_mmio::{readl_relaxed, writel_relaxed};

pub(super) const IGROUPR: usize = 0x080;
pub(super) const ISENABLER: usize = 0x100;
pub(super) const ICENABLER: usize = 0x180;
pub(super) const ISPENDR: usize = 0x200;
pub(super) const IPRIORITYR: usize = 0x400;
pub(super) const ICFGR: usize = 0xc00;

#[inline(always)]
pub(super) unsafe fn set_masked(base: usize, intid: u32, masked: bool) {
    if !masked && intid >= 16 {
        moa_barrier::system_complete();
    }
    // SAFETY: 调用方已验证当前寄存器窗口和中断号。
    unsafe {
        writel_relaxed(
            base + (if masked { ICENABLER } else { ISENABLER }) + (intid / 32) as usize * 4,
            1 << (intid % 32),
        );
    }
}

#[inline(always)]
pub(super) unsafe fn irq_enabled(base: usize, intid: u32) -> bool {
    // SAFETY: 调用方提供有效的寄存器窗口和中断号。
    unsafe {
        readl_relaxed(base + ISENABLER + (intid / 32) as usize * 4) & (1 << (intid % 32)) != 0
    }
}

pub(super) unsafe fn wait_bits(address: usize, mask: u32, value: u32) -> bool {
    for _ in 0..1_000_000 {
        // SAFETY: 调用方保证该状态寄存器持续可读。
        if unsafe { readl_relaxed(address) } & mask == value {
            return true;
        }
        moa_barrier::cpu_relax();
    }
    false
}
