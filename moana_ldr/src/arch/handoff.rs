//! 从加载器的异常级和地址空间切换到本核内核入口。

use moa_uapi::PhysAddr;

use crate::packages::KernelLaunch;

/// 写入本核中断控制器基址，安装临时高地址页表，再跳转到内核入口。
/// `x0` 携带 `BootInfo` 的内核虚拟地址。
/// 跳转沿用加载器的 `TTBR0`，内核接管高地址栈和异常向量后再切换低地址页表。
/// # Safety
/// 须在裸机 `EL1` 调用。目标页表、映像和 `BootInfo` 须已准备和发布。
/// 调用核须独占 `BootInfo` 中的本核中断控制器基址字段。
/// 内核入口接管栈、异常向量及页表，并最终停止使用加载器资源。
pub(crate) unsafe fn enter_kernel(launch: &KernelLaunch, local_base: PhysAddr) -> ! {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use core::arch::asm;

            use moa_boot::BootInfo;

            use super::regs::TCR_EPD1;
            use super::trap::disable_exceptions;

            disable_exceptions();
            let info = launch.bootinfo_phys.value() as *mut BootInfo;
            // SAFETY: 当前核独占此字段，TTBR0 恒等映射仍有效。
            unsafe { (*info).irqchip_local_base = local_base };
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
            let _ = (launch, local_base);
            unreachable!("kernel handoff requires an AArch64 bare-metal softfloat target")
        }
    }
}
