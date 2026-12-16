// SPDX-License-Identifier: Apache-2.0
//! 本核的固件管理 Spectre v4 缓解。

use moa_boot::{KernelBootStatus, Result, SmcccWorkaround};

use crate::arch::regs;
use crate::config::KernelConfig;

/// 核验并启用本核由固件管理的 Spectre v4 缓解。
pub(crate) fn check_ssbd<C: KernelConfig>() -> Result<()> {
    const SSBS_SHIFT: u32 = 4;
    const NOT_REQUIRED: i32 = -2;
    const UNAFFECTED: i32 = 1;

    if const { !C::CPU_CAP.has_mitigation_v4 } {
        return Ok(());
    }
    // 带架构 SSBS 的核心可以由操作系统管理，所需的状态维护与固件路径不同。
    if (regs::id_aa64pfr1_el1() >> SSBS_SHIFT) & 0xf != 0 {
        return Err(KernelBootStatus::CPU_CAP_MISMATCH);
    }
    let workaround = SmcccWorkaround::StoreBypass;
    // SAFETY: 本核没有架构 SSBS，且在 EL1 使用板型配置的固件通道。
    match unsafe { C::PSCI_CONDUIT.workaround_status(workaround) } {
        0 => {
            // SAFETY: 查询确认支持 WA2，启用并持续保持缓解。
            unsafe { C::PSCI_CONDUIT.apply_workaround(workaround) };
            Ok(())
        },
        NOT_REQUIRED | UNAFFECTED => Ok(()),
        _ => Err(KernelBootStatus::CPU_CAP_MISMATCH),
    }
}
