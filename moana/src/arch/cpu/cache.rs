// SPDX-License-Identifier: Apache-2.0
//! 维护用户映射的数据和指令缓存。

use moa_align::align_down;
use moa_boot::Result;
use moa_uapi::FrameOp;

use crate::config::KernelConfig;

/// 允许用户态按虚拟地址维护缓存，并读取缓存维护步长。
#[moa_sec_macros::init]
pub(crate) fn check_user_cache_maintenance() -> Result<()> {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use moa_boot::KernelBootStatus;

            use crate::arch::regs;

            const SCTLR_UCT: u64 = 1 << 15;
            const SCTLR_UCI: u64 = 1 << 26;
            const USER_CACHE_ACCESS: u64 = SCTLR_UCT | SCTLR_UCI;

            let control = regs::sctlr_el1() | USER_CACHE_ACCESS;
            // SAFETY: 本核在 EL1 屏蔽异常，尚未运行用户线程，其余控制位保持原值。
            unsafe {
                core::arch::asm!("msr sctlr_el1, {}", in(reg) control,
                    options(nostack, preserves_flags));
            }
            moa_barrier::context_sync();
            (regs::sctlr_el1() & USER_CACHE_ACCESS == USER_CACHE_ACCESS)
                .then_some(())
                .ok_or(KernelBootStatus::CPU_CAP_MISMATCH)
        },
        _ => unreachable!(),
    }
}

/// 判断缓存维护是否按用户虚拟地址访问缓存行。
#[inline]
pub(crate) const fn cache_uses_va<C: KernelConfig>(operation: FrameOp) -> bool {
    !(matches!(operation, FrameOp::UnifyInstruction)
        && C::CPU_CAP.has_cache_idc
        && C::CPU_CAP.has_cache_dic)
}

/// 计算下一批的边界，目标为至多 64 条维护指令。
/// 当一个对齐单元需要更多指令时，每批处理一个对齐单元。
#[inline]
pub(crate) fn cache_batch_end<C: KernelConfig>(operation: FrameOp, start: u64, end: u64) -> u64 {
    const OPERATIONS: u64 = 64;
    let data_step = u64::from(C::DCACHE_MAINTENANCE_STEP_BYTES);
    let data_line = u64::from(C::DCACHE_LINE_BYTES);
    let instruction_step = u64::from(C::ICACHE_MAINTENANCE_STEP_BYTES);
    let instruction_line = u64::from(C::ICACHE_LINE_BYTES);
    let (alignment, bytes) = match operation {
        FrameOp::InvalidateData => (data_line, OPERATIONS * data_step),
        FrameOp::UnifyInstruction if C::CPU_CAP.has_cache_idc => {
            (instruction_line, OPERATIONS * instruction_step)
        },
        FrameOp::UnifyInstruction if !C::CPU_CAP.has_cache_dic => {
            let alignment = data_line.max(instruction_line);
            (alignment, (OPERATIONS / 2) * data_step.min(instruction_step))
        },
        _ => (data_step, OPERATIONS * data_step),
    };
    let span = align_down(bytes, alignment).max(alignment);
    (align_down(start, alignment) + span).min(end)
}

/// 将数据写回到一致性点，返回前等待设备可观察到结果。
pub(crate) unsafe fn clean_data<C: KernelConfig, const SINGLE_LINE: bool>(start: u64, end: u64) {
    for_each_line::<SINGLE_LINE>(start, end, u64::from(C::DCACHE_MAINTENANCE_STEP_BYTES), |va| {
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                // SAFETY: 调用方已验证当前 TTBR0 中的整段映射，指令只使用段内 VA。
                unsafe {
                    core::arch::asm!("dc cvac, {}", in(reg) va, options(nostack, preserves_flags));
                };
            },
            _ => {
                let _ = va;
                unreachable!()
            },
        }
    });
    moa_barrier::system_complete();
}

/// 使数据到一致性点的缓存副本失效，保留首尾行内请求范围之外的脏数据。
pub(crate) unsafe fn invalidate_data<C: KernelConfig, const SINGLE_LINE: bool>(
    start: u64,
    end: u64,
) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use core::arch::asm;

            use moa_align::align_up;

            let line = u64::from(C::DCACHE_LINE_BYTES);
            if SINGLE_LINE {
                // SAFETY: 范围已验证，且最多触及一条硬件缓存行。
                unsafe {
                    if end - start == line {
                        asm!("dc ivac, {}", in(reg) start, options(nostack, preserves_flags));
                    } else {
                        asm!("dc civac, {}", in(reg) start, options(nostack, preserves_flags));
                    }
                }
                moa_barrier::system_complete();
                return;
            }
            let first = align_up(start, line);
            let tail = align_down(end, line);
            // SAFETY: 调用方已验证映射可写。边界按硬件行判断，完整行按板型步长遍历。
            unsafe {
                if start < first {
                    asm!("dc civac, {}", in(reg) start, options(nostack, preserves_flags));
                }
                for_each_line::<false>(
                    first,
                    tail,
                    u64::from(C::DCACHE_MAINTENANCE_STEP_BYTES),
                    |va| {
                        asm!("dc ivac, {}", in(reg) va, options(nostack, preserves_flags));
                    },
                );
                if tail < end && first <= tail {
                    asm!("dc civac, {}", in(reg) tail, options(nostack, preserves_flags));
                }
            }
            moa_barrier::system_complete();
        },
        _ => {
            let _ = (start, end, C::DCACHE_LINE_BYTES);
            unreachable!()
        },
    }
}

/// 将数据写回到一致性点，并使缓存副本失效。
pub(crate) unsafe fn clean_invalidate_data<C: KernelConfig, const SINGLE_LINE: bool>(
    start: u64,
    end: u64,
) {
    for_each_line::<SINGLE_LINE>(start, end, u64::from(C::DCACHE_MAINTENANCE_STEP_BYTES), |va| {
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                // SAFETY: 调用方已验证当前 TTBR0 中的整段映射，指令只使用段内 VA。
                unsafe {
                    core::arch::asm!("dc civac, {}", in(reg) va, options(nostack, preserves_flags));
                };
            },
            _ => {
                let _ = va;
                unreachable!()
            },
        }
    });
    moa_barrier::system_complete();
}

/// 同步代码到统一点，使本核随后通过目标用户 VA 取到修改后的指令。
pub(crate) unsafe fn unify_instruction<C: KernelConfig, const SINGLE_LINE: bool>(
    start: u64,
    end: u64,
) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use core::arch::asm;

            // SAFETY: 需要逐行维护时，调用方已安装并验证目标用户映射。
            unsafe {
                if C::CPU_CAP.has_cache_idc {
                    moa_barrier::inner_store_complete();
                } else {
                    for_each_line::<SINGLE_LINE>(
                        start,
                        end,
                        u64::from(C::DCACHE_MAINTENANCE_STEP_BYTES),
                        |va| {
                            asm!("dc cvau, {}", in(reg) va, options(nostack, preserves_flags));
                        },
                    );
                    asm!("dsb ish", options(nostack, preserves_flags));
                }
                if !C::CPU_CAP.has_cache_dic {
                    let step = u64::from(C::ICACHE_MAINTENANCE_STEP_BYTES);
                    let invalidate = |va: u64| {
                        asm!("ic ivau, {}", in(reg) va, options(nostack, preserves_flags));
                    };
                    if SINGLE_LINE
                        && (C::DCACHE_MAINTENANCE_STEP_BYTES <= C::ICACHE_MAINTENANCE_STEP_BYTES
                            || (start ^ (end - 1)) < step)
                    {
                        invalidate(start);
                    } else {
                        for_each_line::<false>(start, end, step, invalidate);
                    }
                    asm!("dsb ish", options(nostack, preserves_flags));
                }
            }
            moa_barrier::context_sync();
        },
        _ => {
            let _ = (start, end, C::CPU_CAP);
            unreachable!()
        },
    }
}

/// 每个步长区间只访问一个段内地址，起点可位于首行中间。
#[inline(always)]
fn for_each_line<const SINGLE_LINE: bool>(
    start: u64,
    end: u64,
    step: u64,
    mut operation: impl FnMut(u64),
) {
    if SINGLE_LINE {
        operation(start);
    } else if start < end {
        operation(start);
        let mut va = align_down(start, step) + step;
        while va < end {
            operation(va);
            va += step;
        }
    }
}
