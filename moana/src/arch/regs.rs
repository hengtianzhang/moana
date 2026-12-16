// SPDX-License-Identifier: Apache-2.0
//! 内核使用的 `AArch64` 系统寄存器读取操作。

/// 定义内核在 EL1 读取本核系统寄存器的函数。
macro_rules! read_register {
    ($reg:ident $(, $vis:vis)?) => {
        #[inline(always)]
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
read_register!(id_aa64pfr1_el1, pub(super));
read_register!(id_aa64dfr0_el1, pub(super));
read_register!(id_aa64isar0_el1, pub(super));
read_register!(id_aa64isar1_el1, pub(super));
read_register!(id_aa64mmfr0_el1, pub(super));
read_register!(id_aa64mmfr1_el1, pub(super));
read_register!(midr_el1, pub(super));
read_register!(ctr_el0, pub(super));
read_register!(clidr_el1, pub(super));
read_register!(esr_el1, pub(super));
read_register!(far_el1, pub(super));
read_register!(tcr_el1, pub(super));
read_register!(cntkctl_el1, pub(super));
read_register!(pmcr_el0, pub(super));
read_register!(pmceid0_el0, pub(super));
read_register!(pmceid1_el0, pub(super));
read_register!(pmovsclr_el0, pub(super));
read_register!(pmxevcntr_el0, pub(super));
read_register!(pmccntr_el0, pub(super));
read_register!(sctlr_el1, pub(super));
