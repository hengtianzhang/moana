// SPDX-License-Identifier: Apache-2.0
//! 本核的 TLB 失效操作。

use crate::config::KernelConfig;

/// 撤销给定 ASID 在本核缓存的地址翻译。
#[inline(always)]
pub(crate) unsafe fn tlb_invalidate_asid(asid: u16) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: 调用方已提交该 ASID 的页表修改，本核独占写入。
            unsafe {
                core::arch::asm!("dsb ishst", "tlbi aside1, {asid}", "dsb ish", "isb",
                    asid = in(reg) u64::from(asid) << 48, options(nostack));
            }
        },
        _ => {
            let _ = asid;
            unreachable!()
        },
    }
}

/// 失效一批本核 ASID，共用一次写入发布和失效完成屏障。
#[inline]
pub(crate) unsafe fn tlb_invalidate_asids(asids: &mut impl Iterator<Item = u16>) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use core::arch::asm;

            let Some(mut asid) = asids.next() else { return };
            moa_barrier::inner_store_complete();
            loop {
                // SAFETY: 所有标识均属于本核，重用前统一等待失效完成。
                unsafe { asm!("tlbi aside1, {}", in(reg) u64::from(asid) << 48, options(nostack)) };
                let Some(next) = asids.next() else { break };
                asid = next;
            }
            // SAFETY: 等待所有本核失效完成，再同步执行上下文。
            unsafe { asm!("dsb ish", "isb", options(nostack)) };
        },
        _ => {
            let _ = asids;
            unreachable!()
        },
    }
}

/// 撤销一个用户页或块在本核的翻译，VA 已按叶描述符覆盖的粒度对齐。
#[inline(always)]
pub(crate) unsafe fn tlb_invalidate_leaf(asid: u16, address: u64) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            let operand = (u64::from(asid) << 48) | (address >> 12);
            // SAFETY: VA 属于 48 位 TTBR0 空间，调用者已清除对应叶描述符。
            unsafe {
                core::arch::asm!("dsb ishst", "tlbi vale1, {operand}", "dsb ish", "isb",
                    operand = in(reg) operand, options(nostack));
            }
        },
        _ => {
            let _ = (asid, address);
            unreachable!()
        },
    }
}

/// 失效已摘除子树的翻译及页表遍历缓存。
#[inline]
pub(crate) unsafe fn tlb_invalidate_table<C: KernelConfig>(asid: u16, address: u64, bits: u32) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use moa_boot::{PAGE_SIZE, PMD_SIZE, PUD_SIZE};

            const PMD_BITS: u32 = PMD_SIZE.ilog2();
            const PUD_BITS: u32 = PUD_SIZE.ilog2();
            const RANGE_TG_4K: u64 = 1 << 46;
            const RANGE_SCALE_SHIFT: u32 = 44;
            const RANGE_NUM_SHIFT: u32 = 39;
            if const { C::CPU_CAP.has_tlb_range } {
                let fields = match bits {
                    // 512 页 = 8 × 64，262144 页 = 4 × 65536。
                    PMD_BITS => Some((1 << RANGE_SCALE_SHIFT) | (7 << RANGE_NUM_SHIFT)),
                    PUD_BITS => Some((3 << RANGE_SCALE_SHIFT) | (3 << RANGE_NUM_SHIFT)),
                    _ => None,
                };
                if let Some(fields) = fields {
                    let start = moa_align::align_down(address, 1 << bits);
                    let operand =
                        (u64::from(asid) << 48) | RANGE_TG_4K | fields | (start / PAGE_SIZE);
                    // SAFETY: 启动已核验 RANGE。TTL 为零，失效覆盖整个子树及遍历缓存。
                    unsafe {
                        core::arch::asm!(".arch_extension tlb-rmi", "dsb ishst", "tlbi rvae1, {}",
                            "dsb ish", "isb", in(reg) operand, options(nostack));
                    }
                    return;
                }
            }
            // SAFETY: 调用方已断开子树，失效本核整个 ASID 涵盖该子树。
            unsafe { tlb_invalidate_asid(asid) };
        },
        _ => {
            let _ = (C::CPU_CAP.has_tlb_range, asid, address, bits);
            unreachable!()
        },
    }
}
