//! 从加载器的异常级和地址空间切换到本核内核入口。

use moa_uapi::PhysRange;

use crate::config::LoaderConfig;
use crate::packages::KernelLaunch;

/// 返回加载器从入口到 BSS 末尾的完整物理区间。
pub(crate) fn loader_range() -> PhysRange {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            unsafe extern "C" {
                static _head: u8;
                static _end: u8;
            }
            PhysRange::new((&raw const _head).addr() as u64, (&raw const _end).addr() as u64)
        }
        _ => unreachable!("loader image requires an AArch64 bare-metal softfloat target"),
    }
}

/// 将新写入的可执行内存清理到一致点，供其他核取指。
pub(crate) fn clean_kernel_code<C: LoaderConfig>(range: &PhysRange) {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use core::arch::asm;

            use moa_align::align_down;

            let step = u64::from(C::DCACHE_MAINTENANCE_STEP_BYTES);
            let mut line = align_down(range.start.value(), step);
            while line < range.end.value() {
                // SAFETY: 调用方提供装载后仍保持恒等映射的可执行内存范围。
                unsafe { asm!("dc cvac, {line}", line = in(reg) line, options(nostack, preserves_flags)) };
                line += step;
            }
            // SAFETY: 屏障等待上面的缓存清理在内共享域完成。
            unsafe { asm!("dsb ish", options(nostack, preserves_flags)) };
        }
        _ => {
            let _ = (range, C::DCACHE_MAINTENANCE_STEP_BYTES);
            unreachable!("instruction cache preparation requires an AArch64 bare-metal softfloat target")
        }
    }
}

/// 安装本核临时高地址页表，以 `x0` 传入 `BootInfo` 的内核虚拟地址并跳转。
/// 跳转沿用加载器的 `TTBR0`，内核接管高地址栈和异常向量后再切换低地址页表。
/// # Safety
/// 须在裸机 `EL1` 调用。目标页表、映像和 `BootInfo` 须已准备和发布。
/// 内核入口接管栈、异常向量及页表，并最终停止使用加载器资源。
pub(crate) unsafe fn enter_kernel(launch: &KernelLaunch) -> ! {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use core::arch::asm;

            use super::regs::TCR_EPD1;
            use super::trap::disable_exceptions;

            disable_exceptions();
            // SAFETY: TTBR0 保持跳转指令可达，调用者提供的 TTBR1 覆盖入口和 BootInfo。
            unsafe {
                asm!(
                    "dsb ishst",
                    "msr ttbr1_el1, x2",
                    "mrs x9, tcr_el1",
                    "bic x9, x9, #{epd1}",
                    "msr tcr_el1, x9",
                    "isb",
                    "tlbi vmalle1",
                    "ic iallu",
                    "dsb nsh",
                    "isb",
                    "mov x30, xzr",
                    "br x1",
                    epd1 = const TCR_EPD1,
                    in("x0") launch.bootinfo,
                    in("x1") launch.entry,
                    in("x2") launch.pgd.value(),
                    options(noreturn, nostack),
                );
            }
        }
        _ => {
            let _ = launch;
            unreachable!("kernel handoff requires an AArch64 bare-metal softfloat target")
        }
    }
}
