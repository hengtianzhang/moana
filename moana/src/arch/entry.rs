// SPDX-License-Identifier: Apache-2.0
//! 加载器进入本核内核映像后的高地址汇编入口。

use crate::config::KernelConfig;
use crate::init::start_kernel;

/// 由 `#[moana::runtime]` 生成的 `_head` 跳入，接管本核栈、异常向量和 `TTBR0_EL1` 后进入 Rust。
///
/// # Safety
/// 加载器须在屏蔽异常的 `EL1h` 跳入，`x0` 须携带本核 `BootInfo` 的高地址。
/// 高地址映射须覆盖启动信息、内核代码、异常向量和可写内核栈。
/// 加载器须已填写并发布 `BootInfo::idmap_pgd` 指向的本核页表。
#[doc(hidden)]
#[moa_sec_macros::naked]
#[moa_sec_macros::head]
pub unsafe extern "C" fn __entry<C: KernelConfig>() -> ! {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use core::mem::offset_of;

            use moa_boot::BootInfo;

            use super::regs;

            unsafe extern "C" {
                static vector: u8;
            }

            core::arch::naked_asm!(
                "adrp x9, __stack_top",
                "add sp, x9, :lo12:__stack_top",

                "adrp x8, {vector}",
                "add x8, x8, :lo12:{vector}",
                "msr vbar_el1, x8",
                "isb",

                // 从高地址 BootInfo 取得本核私有 RAM 的恒等映射根表。
                "ldr x9, [x0, #{IDMAP_PGD}]",
                "dsb ish",
                "mrs x10, tcr_el1",
                "orr x10, x10, #{TCR_EPD0}",
                "msr tcr_el1, x10",
                "isb",

                // 低地址页表遍历已暂停，清除本核旧翻译后安装新根。
                "tlbi vmalle1",
                "dsb nsh",
                "isb",
                "msr ttbr0_el1, x9",
                "isb",
                "bic x10, x10, #{TCR_EPD0}",
                "msr tcr_el1, x10",
                "isb",

                "mov x29, #0",
                "mov x30, #0",
                "b {start_kernel}",
                IDMAP_PGD = const offset_of!(BootInfo, idmap_pgd),
                TCR_EPD0 = const regs::TCR_EPD0,
                vector = sym vector,
                start_kernel = sym start_kernel::<C>,
            )
        }
        _ => {
            let _ = start_kernel::<C>;
            unreachable!()
        }
    }
}
