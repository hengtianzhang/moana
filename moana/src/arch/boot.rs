// SPDX-License-Identifier: Apache-2.0
//! 加载器进入本核内核映像后的高地址汇编入口。

use super::trap::vector;
use crate::config::KernelConfig;
use crate::init::start_kernel;

/// 由 `#[moana::runtime]` 生成的 `_head` 跳入，先置位 DAIF，再接管本核栈和异常向量，
/// 然后校验启动信息并切换 `TTBR0_EL1`。
///
/// # Safety
/// 加载器须在屏蔽异常的 `EL1h` 跳入，`x0` 须携带本核 `BootInfo` 的高地址。
/// 高地址映射须覆盖启动信息、内核代码、异常向量和可写内核栈。
/// 即使启动信息的标识错误，固定头部仍须已初始化、有效对齐并可访问，状态字须可写。
/// 标识有效时，`x0` 指向整个启动信息块，区间表须已初始化并在内核读取期间保持只读。
/// 加载器须已填写并发布 `BootInfo::idmap_pgd` 指向的本核页表。
#[doc(hidden)]
#[moa_sec_macros::naked]
#[moa_sec_macros::head]
pub unsafe extern "C" fn __entry<C: KernelConfig>() -> ! {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            use core::mem::offset_of;
            use core::ptr;

            use moa_boot::{BootInfo, KERNEL_LINK_BASE, KERNEL_OFFSET, KernelBootStatus};

            use super::regs;
            use crate::arch;

            #[moa_sec_macros::init]
            extern "C" fn validate_bootinfo(bootinfo: &BootInfo) -> &BootInfo {
                if bootinfo.magic != BootInfo::MAGIC {
                    bootinfo.report_kernel_status(KernelBootStatus::INVALID_BOOTINFO_MAGIC);
                    arch::__halt();
                }
                let len = u64::from(bootinfo.byte_len);
                let addr = ptr::from_ref(bootinfo).addr() as u64;
                if len > KERNEL_OFFSET || addr != KERNEL_LINK_BASE - len {
                    bootinfo.report_kernel_status(KernelBootStatus::INVALID_BOOTINFO_LAYOUT);
                    arch::__halt();
                }
                bootinfo
            }

            core::arch::naked_asm!(
                "msr daifset, #0xf",
                "msr tpidr_el1, xzr",
                "mov x29, #0",
                "mov x30, #0",

                "adrp x9, __stack_top",
                "add sp, x9, :lo12:__stack_top",

                "adrp x8, {vector}",
                "add x8, x8, :lo12:{vector}",
                "msr vbar_el1, x8",
                "isb",

                // 校验函数返回同一个 BootInfo 地址到 x0。
                "bl {validate_bootinfo}",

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

                "b {start_kernel}",

                IDMAP_PGD = const offset_of!(BootInfo, idmap_pgd),
                TCR_EPD0 = const regs::TCR_EPD0,
                vector = sym vector::<C>,
                validate_bootinfo = sym validate_bootinfo,
                start_kernel = sym start_kernel::<C>,
            )
        }
        _ => {
            let _ = (start_kernel::<C>, vector::<C>);
            unreachable!()
        }
    }
}
