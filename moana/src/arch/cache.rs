// SPDX-License-Identifier: Apache-2.0
//! 在目标用户地址空间维护数据缓存和指令缓存。

use moa_align::align_down;
use moa_barrier::system_complete;

use crate::config::KernelConfig;

/// 将数据写回到一致性点，返回前等待设备可观察到结果。
pub(crate) unsafe fn clean_data<C: KernelConfig>(start: u64, end: u64) {
    for_each_line(start, end, u64::from(C::DCACHE_MAINTENANCE_STEP_BYTES), |va| {
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                // SAFETY: 调用方已验证当前 TTBR0 中的整段映射，指令只使用段内 VA。
                unsafe { core::arch::asm!("dc cvac, {}", in(reg) va, options(nostack, preserves_flags)) };
            }
            _ => { let _ = va; unreachable!() }
        }
    });
    system_complete();
}

/// 使数据到一致性点的缓存副本失效，保留首尾行内请求范围之外的脏数据。
pub(crate) unsafe fn invalidate_data<C: KernelConfig>(start: u64, end: u64) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use core::arch::asm;
            use moa_align::align_up;

            let first = align_up(start, u64::from(C::DCACHE_LINE_BYTES));
            let tail = align_down(end, u64::from(C::DCACHE_LINE_BYTES));
            // SAFETY: 调用方已验证映射可写。边界按硬件行判断，完整行按板型步长遍历。
            unsafe {
                if start < first {
                    asm!("dc civac, {}", in(reg) start, options(nostack, preserves_flags));
                }
                for_each_line(first, tail, u64::from(C::DCACHE_MAINTENANCE_STEP_BYTES), |va| {
                    asm!("dc ivac, {}", in(reg) va, options(nostack, preserves_flags));
                });
                if tail < end && first <= tail {
                    asm!("dc civac, {}", in(reg) tail, options(nostack, preserves_flags));
                }
            }
            system_complete();
        }
        _ => { let _ = (start, end, C::DCACHE_LINE_BYTES); unreachable!() }
    }
}

/// 将数据写回到一致性点，并使缓存副本失效。
pub(crate) unsafe fn clean_invalidate_data<C: KernelConfig>(start: u64, end: u64) {
    for_each_line(start, end, u64::from(C::DCACHE_MAINTENANCE_STEP_BYTES), |va| {
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                // SAFETY: 调用方已验证当前 TTBR0 中的整段映射，指令只使用段内 VA。
                unsafe { core::arch::asm!("dc civac, {}", in(reg) va, options(nostack, preserves_flags)) };
            }
            _ => { let _ = va; unreachable!() }
        }
    });
    system_complete();
}

/// 同步代码到统一点，使本核随后通过目标用户 VA 取到修改后的指令。
pub(crate) unsafe fn unify_instruction<C: KernelConfig>(start: u64, end: u64) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use core::arch::asm;
            use moa_barrier::{context_sync, inner_store_complete};

            // SAFETY: 需要逐行维护时，调用方已安装并验证目标用户映射。
            unsafe {
                if C::CPU_CAP.has_cache_idc {
                    inner_store_complete();
                } else {
                    for_each_line(start, end, u64::from(C::DCACHE_MAINTENANCE_STEP_BYTES), |va| {
                        asm!("dc cvau, {}", in(reg) va, options(nostack, preserves_flags));
                    });
                    asm!("dsb ish", options(nostack, preserves_flags));
                }
                if !C::CPU_CAP.has_cache_dic {
                    for_each_line(start, end, u64::from(C::ICACHE_MAINTENANCE_STEP_BYTES), |va| {
                        asm!("ic ivau, {}", in(reg) va, options(nostack, preserves_flags));
                    });
                    asm!("dsb ish", options(nostack, preserves_flags));
                }
            }
            context_sync();
        }
        _ => { let _ = (start, end, C::CPU_CAP); unreachable!() }
    }
}

/// 同步通过内核直映写入的指令。旧用户映射可能已撤销，因此清除本核的全部指令缓存。
pub(crate) unsafe fn sync_debug_instruction<C: KernelConfig>(address: u64) {
    // SAFETY: 调用者保活本核私有代码页，address 指向直映内的完整指令字。
    unsafe { clean_data::<C>(address, address + size_of::<u32>() as u64) };
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: 代码只在本核执行，ISB 使本核后续取指观察到新指令。
            unsafe { core::arch::asm!("ic iallu", "dsb nsh", "isb", options(nostack)) };
        }
        _ => unreachable!(),
    }
}

/// 每个步长区间只访问一个段内地址，起点可位于首行中间。
#[inline(always)]
fn for_each_line(start: u64, end: u64, step: u64, mut operation: impl FnMut(u64)) {
    if start < end {
        operation(start);
        let mut va = align_down(start, step) + step;
        while va < end {
            operation(va);
            va += step;
        }
    }
}
