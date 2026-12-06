// SPDX-License-Identifier: Apache-2.0
//! 本核的 TLB 失效操作。

use core::arch::asm;

/// 撤销给定 ASID 在本核缓存的地址翻译。
#[inline(always)]
pub(crate) unsafe fn tlb_invalidate_asid(asid: u16) {
    // SAFETY: 调用方已提交该 ASID 页表修改；本核无其他页表写入者。
    unsafe {
        asm!("dsb ishst", "tlbi aside1, {asid}", "dsb ish", "isb",
            asid = in(reg) u64::from(asid) << 48, options(nostack));
    }
}

/// 撤销一个用户页或块在本核的翻译，VA 已按叶描述符覆盖的粒度对齐。
#[inline(always)]
pub(crate) unsafe fn tlb_invalidate_asid_va(asid: u16, address: u64) {
    let operand = (u64::from(asid) << 48) | (address >> 12);
    // SAFETY: VA 属于 48 位 TTBR0 空间，调用者已清除对应叶描述符。
    unsafe {
        asm!("dsb ishst", "tlbi vae1, {operand}", "dsb ish", "isb",
            operand = in(reg) operand, options(nostack));
    }
}
