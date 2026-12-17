// SPDX-License-Identifier: Apache-2.0
//! 本核的 Spectre v2 和 BHB 缓解。

use moa_boot::{KernelBootStatus, Result, SmcccWorkaround};

use crate::arch::{Pfr0, regs};
use crate::config::KernelConfig;

const MIDR_MODEL_MASK: u64 = 0xff0f_fff0;
const MIDR_CORTEX_A72: u64 = 0x410f_d080;

const SMCCC_SUCCESS: i32 = 0;
const SMCCC_UNAFFECTED: i32 = 1;

/// 本核在启动时选定的勘误策略。
#[derive(Debug)]
pub(crate) struct ErrataState {
    needs_wa1: bool,
    needs_wa3: bool,
}

impl ErrataState {
    pub(crate) const WA3_OFFSET: usize = core::mem::offset_of!(Self, needs_wa3);

    pub(crate) const fn new() -> Self {
        Self { needs_wa1: false, needs_wa3: false }
    }

    #[moa_sec_macros::init]
    pub(crate) fn check_branch_mitigation<C: KernelConfig>(&mut self, pfr0: Pfr0) -> Result<()> {
        if const { !C::CPU_CAP.has_mitigation_v2 && !C::CPU_CAP.has_mitigation_bhb } {
            return Ok(());
        }
        if C::CPU_CAP.has_mitigation_bhb && regs::midr_el1() & MIDR_MODEL_MASK != MIDR_CORTEX_A72 {
            return Err(KernelBootStatus::CPU_CAP_MISMATCH);
        }
        if pfr0.has_csv2() {
            return Ok(());
        }
        let workaround = SmcccWorkaround::BranchPredictor;
        // SAFETY: 本核启动时使用已经校验的板型固件通道。
        self.needs_wa1 = match unsafe { C::PSCI_CONDUIT.workaround_status(workaround) } {
            SMCCC_SUCCESS => true,
            SMCCC_UNAFFECTED => false,
            _ => {
                if const { C::CPU_CAP.has_mitigation_bhb } {
                    let workaround = SmcccWorkaround::BranchHistory;
                    // SAFETY: 使用与 WA1 查询相同的固件通道。
                    if unsafe { C::PSCI_CONDUIT.workaround_status(workaround) } == SMCCC_SUCCESS {
                        self.needs_wa3 = true;
                        return Ok(());
                    }
                }
                return Err(KernelBootStatus::CPU_CAP_MISMATCH);
            },
        };
        Ok(())
    }

    /// 切换用户地址空间或处理特定 EL0 异常时执行 WA1。
    #[inline(always)]
    pub(crate) fn harden_branch_predictor<C: KernelConfig>(&self) {
        if C::CPU_CAP.has_mitigation_v2 && self.needs_wa1 {
            // SAFETY: 启动时已为本核确认固件支持 WA1。
            unsafe { C::PSCI_CONDUIT.apply_workaround(SmcccWorkaround::BranchPredictor) };
        }
    }

    /// # Safety
    /// 启动时须已为本核确认固件支持 WA3。
    #[inline(never)]
    pub(crate) unsafe extern "C" fn apply_wa3<C: KernelConfig>() {
        // SAFETY: 调用方已校验固件接口。
        unsafe { C::PSCI_CONDUIT.apply_workaround(SmcccWorkaround::BranchHistory) };
    }
}
