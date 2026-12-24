//! Switch from the loader's exception level and address space to this core's kernel entry point.

use crate::packages::KernelLaunch;

/// Install this core's temporary high-address page table, passing the kernel virtual address from
/// `BootInfo` via `x0`, then jump.
/// Jump retains the loader's `TTBR0`. The kernel takes over the high-address stack and exception
/// vectors before switching to the low-address page table.
/// # Safety
///
/// Must be called from bare metal EL1. The target page table, image, and `BootInfo` must be
/// prepared and published. The kernel entry takes over the stack, exception vectors, and page
/// table, and ultimately stops using loader resources.
pub(crate) unsafe fn enter_kernel(launch: &KernelLaunch) -> ! {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use core::arch::asm;

            use moa_boot::TCR_EPD1;

            use super::trap::disable_exceptions;

            disable_exceptions();
            // SAFETY: TTBR0 keeps jump instructions accessible, with the caller-provided TTBR1
            // covering entry and BootInfo.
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
        },
        _ => {
            let _ = launch;
            unreachable!("kernel handoff requires an AArch64 bare-metal softfloat target")
        },
    }
}
