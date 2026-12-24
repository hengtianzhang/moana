// SPDX-License-Identifier: Apache-2.0
//! Firmware management for Spectre v4 mitigation on this core.

use moa_boot::{KernelBootStatus, Result, SmcccWorkaround};

use crate::arch::regs;
use crate::config::KernelConfig;

/// Validate and enable Spectre v4 mitigation on this core managed by firmware.
pub(crate) fn check_ssbd<C: KernelConfig>() -> Result<()> {
    const SSBS_SHIFT: u32 = 4;
    const NOT_REQUIRED: i32 = -2;
    const UNAFFECTED: i32 = 1;

    if const { !C::CPU_CAP.has_mitigation_v4 } {
        return Ok(());
    }
    // Cores with architecture SSBS can be managed by the operating system, with state maintenance
    // differing from that in firmware paths.
    if (regs::id_aa64pfr1_el1() >> SSBS_SHIFT) & 0xf != 0 {
        return Err(KernelBootStatus::CPU_CAP_MISMATCH);
    }
    let workaround = SmcccWorkaround::StoreBypass;
    // SAFETY: This core lacks architecture SSBS and uses firmware channels with board-type
    // configuration at EL1.
    match unsafe { C::PSCI_CONDUIT.workaround_status(workaround) } {
        0 => {
            // SAFETY: Query confirms support for WA2. Enable and maintain the workaround.
            unsafe { C::PSCI_CONDUIT.apply_workaround(workaround) };
            Ok(())
        },
        NOT_REQUIRED | UNAFFECTED => Ok(()),
        _ => Err(KernelBootStatus::CPU_CAP_MISMATCH),
    }
}
