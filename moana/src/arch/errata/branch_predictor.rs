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
    // CPU 恢复沿用本核内核状态及同一固件通道。WA1 和 WA3 按次调用。
    branch_workaround: Option<SmcccWorkaround>,
}

impl ErrataState {
    pub(crate) const fn new() -> Self {
        Self { branch_workaround: None }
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
        self.branch_workaround = match unsafe { C::PSCI_CONDUIT.workaround_status(workaround) } {
            SMCCC_SUCCESS => Some(workaround),
            SMCCC_UNAFFECTED => None,
            _ => {
                if const { C::CPU_CAP.has_mitigation_bhb } {
                    let workaround = SmcccWorkaround::BranchHistory;
                    // SAFETY: 使用与 WA1 查询相同的固件通道。
                    if unsafe { C::PSCI_CONDUIT.workaround_status(workaround) } == SMCCC_SUCCESS {
                        self.branch_workaround = Some(workaround);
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
        if C::CPU_CAP.has_mitigation_v2
            && self.branch_workaround == Some(SmcccWorkaround::BranchPredictor)
        {
            // SAFETY: 启动时已为本核确认固件支持 WA1。
            unsafe { C::PSCI_CONDUIT.apply_workaround(SmcccWorkaround::BranchPredictor) };
        }
    }

    /// 从 EL0 进入时，在异常分发的首次间接分支前清理分支历史。
    #[inline(never)]
    pub(crate) extern "C" fn harden_bhb_on_entry<C: KernelConfig>(&self) {
        cfg_select! {
            all(target_arch = "aarch64", target_os = "none", target_abi = "softfloat") => {
                if const { C::CPU_CAP.has_mitigation_bhb } {
                    const A72_BHB_ITERATIONS: u8 = 8;

                    if self.branch_workaround == Some(SmcccWorkaround::BranchHistory) {
                        // SAFETY: 启动时已为本核确认固件支持 WA3。
                        unsafe { C::PSCI_CONDUIT.apply_workaround(SmcccWorkaround::BranchHistory) };
                        return;
                    }
                    // SAFETY: 启动已确认 Cortex-A72。循环只使用暂存寄存器及局部标签。
                    unsafe {
                        core::arch::asm!(
                            "mov {count:w}, #{iterations}",
                            "2: b 3f",
                            "3: subs {count:w}, {count:w}, #1",
                            "b.ne 2b",
                            "dsb nsh",
                            "isb",
                            count = out(reg) _,
                            iterations = const A72_BHB_ITERATIONS,
                            options(nostack),
                        );
                    }
                }
            }
            _ => {
                let _ = (self, C::CPU_CAP.has_mitigation_bhb);
                unreachable!()
            }
        }
    }
}
