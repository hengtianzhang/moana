// SPDX-License-Identifier: Apache-2.0
//! 本核的地址翻译控制。

use moa_uapi::PhysAddr;

use crate::config::KernelConfig;

/// 返回用户态时沿用当前地址空间。实际 `TTBR0` 值的 `CnP` 位为零，最低位可用作标记。
pub(crate) const KEEP_VSPACE: u64 = 1;

/// 组合根表物理地址与本核的地址空间标识。
pub(crate) const fn mmu_value(root: PhysAddr, asid: u16) -> u64 {
    root.value() | ((asid as u64) << 48)
}

/// 启用首个用户空间的低地址翻译，使用本核首个用户 ASID。
///
/// # Safety
/// 调用方须保证当前处于 EL1h，异常屏蔽，低地址翻译已停用并完成失效，
/// pgd 指向已完整构建、在任务运行期间有效的页表。
#[moa_sec_macros::init]
pub(crate) unsafe fn install_root_mmu<C: KernelConfig>(pgd: PhysAddr) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use crate::arch::regs::TCR_EPD0;

            // SAFETY: ASID 1 尚未使用，高地址栈和异常向量由 TTBR1 映射。
            unsafe {
                core::arch::asm!(
                    "dsb ishst",
                    "msr ttbr0_el1, {base}",
                    "isb",
                    "mrs {tmp}, tcr_el1",
                    "bic {tmp}, {tmp}, #{EPD0}",
                    ".if {ASID_BITS} == 16",
                    "orr {tmp}, {tmp}, #(1 << 36)",
                    ".else",
                    "bic {tmp}, {tmp}, #(1 << 36)",
                    ".endif",
                    "msr tcr_el1, {tmp}",
                    "mrs {tmp}, cntkctl_el1",
                    "orr {tmp}, {tmp}, #3",
                    "msr cntkctl_el1, {tmp}",
                    "isb",
                    ASID_BITS = const C::ASID_BITS,
                    base = in(reg) mmu_value(pgd, 1),
                    tmp = out(reg) _,
                    EPD0 = const TCR_EPD0,
                    options(nostack, preserves_flags),
                );
            }
        }
        _ => {
            let _ = (pgd, C::ASID_BITS);
            unreachable!()
        }
    }
}

/// 经 TTBR0 恒等映射切换本核的 TTBR1，回到高地址后停用并清空 TTBR0。
///
/// # Safety
/// 须在屏蔽异常的 EL1 调用。offset 是内核镜像的 VA 减 PA，TTBR0 允许执行本函数。
/// pgd 是已填充的 4 KiB 对齐根表，在高地址覆盖当前代码、栈与异常向量。
#[moa_sec_macros::init]
pub(crate) unsafe fn install_kernel_mmu(pgd: PhysAddr, offset: u64) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use crate::arch::regs::{TCR_EPD0, TCR_EPD1};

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

/// 切换到已登记的 ASID 和根表，随后通过该地址空间翻译用户 VA。
pub(crate) unsafe fn switch_mmu(mmu: u64) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            // SAFETY: 调用方屏蔽异常并保活页表，内核代码和栈始终位于 TTBR1。
            unsafe { core::arch::asm!("msr ttbr0_el1, {}", "isb", in(reg) mmu, options(nostack)) };
        }
        _ => {
            let _ = mmu;
            unreachable!()
        }
    }
}

/// 将本核刚写入的用户页表项发布给遍历器，执行上下文由返回 EL0 同步。
pub(crate) fn pte_sync() {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            moa_barrier::inner_store_complete();
        }
        _ => unreachable!(),
    }
}

/// 清零一张由本核独占的 4 KiB 对齐普通内存页。
pub(crate) unsafe fn clear_page(page: *mut u8) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use core::{arch::asm, ptr};

            use moa_sizes::Sizes;

            const DCZID_DZP: u64 = 1 << 4;
            const DCZID_BS_MASK: u64 = 0xf;

            let dczid: u64;
            // SAFETY: DCZID 报告本核允许的清零块大小，DZP 为一时改用普通写入。
            unsafe {
                asm!("mrs {}, dczid_el0", out(reg) dczid, options(nomem, nostack, preserves_flags));
            }
            let step = 4usize << (dczid & DCZID_BS_MASK);
            if dczid & DCZID_DZP == 0 && step <= usize::SZ_4K {
                // SAFETY: 页首按 4 KiB 对齐。步长整除页大小，每轮清两块，整页块只清一次。
                unsafe {
                    asm!(
                        "cmp {step}, #{PAGE_BYTES}",
                        "b.eq 3f",
                        "2:",
                        "dc zva, {page}",
                        "add {page}, {page}, {step}",
                        "3:",
                        "dc zva, {page}",
                        "add {page}, {page}, {step}",
                        "tst {page}, #{PAGE_MASK}",
                        "b.ne 2b",
                        page = inout(reg) page => _,
                        step = in(reg) step,
                        PAGE_BYTES = const usize::SZ_4K,
                        PAGE_MASK = const (usize::SZ_4K - 1),
                        options(nostack),
                    );
                }
            } else {
                // SAFETY: 调用方保证整页均可写。
                unsafe { ptr::write_bytes(page, 0, usize::SZ_4K) };
            }
        }
        _ => {
            let _ = page;
            unreachable!()
        }
    }
}
