// SPDX-License-Identifier: Apache-2.0
//! 校验 PSCI 版本和挂起方式。

use moa_boot::{KernelBootStatus, PsciFunction, Result};

use crate::config::{KernelConfig, SuspendMethod};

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
pub(super) fn check<C: KernelConfig>() -> Result<()> {
    // SAFETY: 内核在 EL1 使用板型指定的固件通道。
    let version = unsafe { C::PSCI_CONDUIT.validate_version() }
        .map_err(|_| KernelBootStatus::UNSUPPORTED_PSCI_VERSION)?;
    let suspend = &C::SUSPEND;
    // SAFETY: PSCI 1.0 起支持按函数编号查询特性。
    let query = |op: PsciFunction| unsafe {
        C::PSCI_CONDUIT.invoke(PsciFunction::Features, u64::from(op.value()), 0, 0)
    };
    let light = suspend.light.as_ref().map(|state| state.method);
    let deep = suspend.deep.as_ref().map(|state| state.method);
    if matches!(deep, Some(SuspendMethod::System))
        && (version < PSCI_1_0 || query(PsciFunction::SystemSuspend) < 0)
    {
        return Err(KernelBootStatus::INVALID_SUSPEND_STATE);
    }
    if light.is_some() || matches!(deep, Some(SuspendMethod::Cpu(_))) {
        let features = if version >= PSCI_1_0 { query(PsciFunction::Suspend) } else { 0 };
        if features < 0 {
            return Err(KernelBootStatus::INVALID_SUSPEND_STATE);
        }
        let (mask, powerdown) = if features & SUSPEND_EXTENDED_FORMAT != 0 {
            (EXTENDED_STATE_MASK, EXTENDED_POWERDOWN)
        } else {
            (ORIGINAL_STATE_MASK, ORIGINAL_POWERDOWN)
        };
        for (method, down) in [(light, false), (deep, true)] {
            if let Some(SuspendMethod::Cpu(parameter)) = method
                && (parameter & !mask != 0 || (parameter & powerdown != 0) != down)
            {
                return Err(KernelBootStatus::INVALID_SUSPEND_STATE);
            }
        }
    }
    Ok(())
}
