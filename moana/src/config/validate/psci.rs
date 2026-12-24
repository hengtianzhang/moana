// SPDX-License-Identifier: Apache-2.0
//! PSCI firmware version validation for this core.

use moa_boot::{KernelBootStatus, PsciFunction, Result};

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

/// Query firmware version via channel specified by board, kernel requires
/// PSCI version at least 0.2.
#[moa_sec_macros::init]
pub(super) fn check<C: KernelConfig>() -> Result<()> {
    // SAFETY: The kernel uses the firmware channel specified by the board at EL1.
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
