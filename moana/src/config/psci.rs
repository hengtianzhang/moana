// SPDX-License-Identifier: Apache-2.0
//! 本核的 PSCI 固件版本校验。

use moa_boot::PsciConduit;

use super::KernelConfig;

const PSCI_0_2: i32 = 0x0000_0002;

/// 通过板型指定的通道查询固件版本，内核要求 PSCI 版本高于 0.2。
#[moa_sec_macros::init]
pub(super) fn check<C: KernelConfig>() -> bool {
    // PSCI_VERSION 返回版本编码或负错误码，两者均按有符号值比较。
    psci_version(C::PSCI_CONDUIT) > PSCI_0_2
}

fn psci_version(conduit: PsciConduit) -> i32 {
    cfg_select! {
        all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
            const PSCI_VERSION: u32 = 0x8400_0000;
            let status: i32;
            macro_rules! invoke {
                ($instruction:literal) => {
                    core::arch::asm!(
                        $instruction,
                        inlateout("w0") PSCI_VERSION => status,
                        inlateout("x1") 0u64 => _,
                        inlateout("x2") 0u64 => _,
                        inlateout("x3") 0u64 => _,
                        inlateout("x4") 0u64 => _,
                        inlateout("x5") 0u64 => _,
                        inlateout("x6") 0u64 => _,
                        inlateout("x7") 0u64 => _,
                        clobber_abi("C"),
                        options(nostack),
                    )
                };
            }

            // SAFETY: 内核在 EL1 使用板型指定的固件通道，仅查询 PSCI 版本。
            unsafe {
                match conduit {
                    PsciConduit::Smc => invoke!("smc #0"),
                    PsciConduit::Hvc => invoke!("hvc #0"),
                }
            }
            status
        }
        _ => {
            let _ = conduit;
            unreachable!()
        }
    }
}
