// SPDX-License-Identifier: Apache-2.0
//! Spectre v2 and BHB mitigation for this core.

use moa_boot::{KernelBootStatus, Result, SmcccWorkaround};

use crate::arch::{Pfr0, regs};
use crate::config::KernelConfig;

const MIDR_MODEL_MASK: u64 = 0xff0f_fff0;
const MIDR_CORTEX_A72: u64 = 0x410f_d080;

const SMCCC_SUCCESS: i32 = 0;
const SMCCC_UNAFFECTED: i32 = 1;

/// This core's errata strategy selected at boot time.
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
        // SAFETY: This core uses the pre-validated board firmware channel at startup.
        self.needs_wa1 = match unsafe { C::PSCI_CONDUIT.workaround_status(workaround) } {
            SMCCC_SUCCESS => true,
            SMCCC_UNAFFECTED => false,
            _ => {
                if const { C::CPU_CAP.has_mitigation_bhb } {
                    let workaround = SmcccWorkaround::BranchHistory;
                    // SAFETY: Use the same firmware channel as WA1 query.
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

    /// Executes WA1 when switching user address spaces or handling specific EL0 exceptions.
    #[inline(always)]
    pub(crate) fn harden_branch_predictor<C: KernelConfig>(&self) {
        if C::CPU_CAP.has_mitigation_v2 && self.needs_wa1 {
            // SAFETY: Firmware support for WA1 is confirmed for this core during startup.
            unsafe { C::PSCI_CONDUIT.apply_workaround(SmcccWorkaround::BranchPredictor) };
        }
    }

    /// # Safety
    ///
    /// Firmware support for WA3 must be confirmed for this core at boot time.
    #[inline(never)]
    pub(crate) unsafe extern "C" fn apply_wa3<C: KernelConfig>() {
        // SAFETY: The caller has validated the firmware interface.
        unsafe { C::PSCI_CONDUIT.apply_workaround(SmcccWorkaround::BranchHistory) };
    }
}
