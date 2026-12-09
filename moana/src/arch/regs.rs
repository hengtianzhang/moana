// SPDX-License-Identifier: Apache-2.0
//! 内核使用的 `AArch64` 系统寄存器和字段。

use moa_time::Tick;

cfg_select! {
    all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
        /// 置位后禁止通过 `TTBR0_EL1` 遍历页表。
        pub(super) const TCR_EPD0: u64 = 1 << 7;
        /// 置位后禁止通过 `TTBR1_EL1` 遍历页表。
        pub(super) const TCR_EPD1: u64 = 1 << 23;
    }
    _ => {}
}

/// 定义内核在 EL1 读取本核系统寄存器的函数。
macro_rules! read_register {
    ($reg:ident $(, $vis:vis)?) => {
        #[inline]
        $($vis)? fn $reg() -> u64 {
            cfg_select! {
                all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                    let value: u64;
                    // SAFETY: 内核在 EL1 读取本核的系统寄存器。
                    unsafe {
                        core::arch::asm!(
                            concat!("mrs {}, ", stringify!($reg)),
                            out(reg) value,
                            options(nomem, nostack, preserves_flags),
                        );
                    }
                    value
                }
                _ => unreachable!(),
            }
        }
    };
}

read_register!(id_aa64pfr0_el1, pub(super));
read_register!(id_aa64dfr0_el1, pub(super));
read_register!(id_aa64isar0_el1, pub(super));
read_register!(id_aa64mmfr0_el1, pub(super));
read_register!(midr_el1, pub(super));
read_register!(ctr_el0, pub(super));
read_register!(clidr_el1, pub(super));
read_register!(esr_el1, pub(super));
read_register!(far_el1, pub(super));
read_register!(cntvct_el0);

/// 当前虚拟计数器的读数。
#[inline]
pub(crate) fn counter() -> Tick {
    Tick::from(cntvct_el0())
}
