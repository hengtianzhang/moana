// SPDX-License-Identifier: Apache-2.0
//! 本核的 PSCI 固件版本校验。

use moa_boot::{KernelBootStatus, PsciFunction};

use crate::config::KernelConfig;

/// 通过板型指定的通道查询固件版本，内核要求 PSCI 版本至少为 0.2。
#[moa_sec_macros::init]
pub(super) fn check<C: KernelConfig>() -> Result<(), KernelBootStatus> {
    // SAFETY: 内核在 EL1 使用板型指定的固件通道。
    let version = unsafe { C::PSCI_CONDUIT.validate_version() }
        .map_err(|_| KernelBootStatus::UNSUPPORTED_PSCI_VERSION)?;
    if C::LIGHT_SLEEP.is_some() || C::DEEP_SLEEP.is_some() {
        let features = if version >= 1 << 16 {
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
        let extended = features & 2 != 0;
        let (mask, state_type) =
            if extended { (0x4fff_ffff, 1 << 30) } else { (0x0301_ffff, 1 << 16) };
        for (state, down) in [(C::LIGHT_SLEEP, false), (C::DEEP_SLEEP, true)] {
            if let Some(state) = state
                && (features < 0
                    || state.parameter & !mask != 0
                    || (state.parameter & state_type != 0) != down)
            {
                return Err(KernelBootStatus::INVALID_SUSPEND_STATE);
            }
        }
    }
    Ok(())
}
