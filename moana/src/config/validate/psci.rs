// SPDX-License-Identifier: Apache-2.0
//! 本核的 PSCI 固件版本校验。

use moa_boot::{KernelBootStatus, PsciFunction};

use crate::config::KernelConfig;

const PSCI_1_0: u32 = 1 << 16;
const SUSPEND_EXTENDED_FORMAT: i32 = 1 << 1;

const ORIGINAL_STATE_ID_MASK: u32 = 0xffff;
const ORIGINAL_POWERDOWN: u32 = 1 << 16;
const ORIGINAL_POWER_LEVEL_MASK: u32 = 0b11 << 24;
const ORIGINAL_STATE_MASK: u32 =
    ORIGINAL_STATE_ID_MASK | ORIGINAL_POWERDOWN | ORIGINAL_POWER_LEVEL_MASK;

const EXTENDED_STATE_ID_MASK: u32 = 0x0fff_ffff;
const EXTENDED_POWERDOWN: u32 = 1 << 30;
const EXTENDED_STATE_MASK: u32 = EXTENDED_STATE_ID_MASK | EXTENDED_POWERDOWN;

/// 通过板型指定的通道查询固件版本，内核要求 PSCI 版本至少为 0.2。
#[moa_sec_macros::init]
pub(super) fn check<C: KernelConfig>() -> Result<(), KernelBootStatus> {
    // SAFETY: 内核在 EL1 使用板型指定的固件通道。
    let version = unsafe { C::PSCI_CONDUIT.validate_version() }
        .map_err(|_| KernelBootStatus::UNSUPPORTED_PSCI_VERSION)?;
    let suspend = &C::SUSPEND;
    if suspend.light.is_some() || suspend.deep.is_some() {
        let features = if version >= PSCI_1_0 {
            unsafe {
                C::PSCI_CONDUIT.invoke(
                    PsciFunction::Features,
                    u64::from(PsciFunction::Suspend.value()),
                    0,
                    0,
                )
            }
        } else {
            0
        };
        if features < 0 {
            return Err(KernelBootStatus::INVALID_SUSPEND_STATE);
        }
        let (mask, powerdown) = if features & SUSPEND_EXTENDED_FORMAT != 0 {
            (EXTENDED_STATE_MASK, EXTENDED_POWERDOWN)
        } else {
            (ORIGINAL_STATE_MASK, ORIGINAL_POWERDOWN)
        };
        for (state, down) in [(suspend.light.as_ref(), false), (suspend.deep.as_ref(), true)] {
            if let Some(state) = state
                && (state.parameter & !mask != 0 || (state.parameter & powerdown != 0) != down)
            {
                return Err(KernelBootStatus::INVALID_SUSPEND_STATE);
            }
        }
    }
    Ok(())
}
