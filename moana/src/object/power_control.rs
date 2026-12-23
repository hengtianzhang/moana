// SPDX-License-Identifier: Apache-2.0
//! 运行期电源管理。跨核操作只接受逻辑核号，由本核私有的启动拓扑提供目标 affinity 和恢复地址。

use moa_boot::PsciFunction;
use moa_time::Tick;
use moa_uapi::{CpuState, ErrorCode, PowerControlOp};

use crate::arch;
use crate::arch::SleepMode;
use crate::config::{KernelConfig, SuspendMethod, SuspendState};
use crate::kernel::{Cap, CapabilityKind, KernelState};
use crate::syscall::{Invocation, InvocationError, Result};

pub(crate) type PowerControlCap = Cap<{ CapabilityKind::PowerControl }>;

const OFFLINE_STATE: SuspendState = SuspendState {
    method: SuspendMethod::Cpu(0),
    exit_ticks: Tick::ZERO,
    timer_wakes: false,
    quiesce_gic: true,
    save_distributor: false,
};

const fn denied() -> InvocationError {
    InvocationError::new(ErrorCode::IllegalOperation)
}

const fn finish_cpu_on(status: i32) -> Result<()> {
    const PSCI_ALREADY_ON: i32 = -4;
    const PSCI_ON_PENDING: i32 = -5;

    match status {
        0 => Ok(()),
        PSCI_ALREADY_ON | PSCI_ON_PENDING => Err(InvocationError::new(ErrorCode::ResourceBusy)),
        _ => Err(denied()),
    }
}

impl KernelState {
    fn remote_cpu_state<C: KernelConfig>(affinity: u64) -> Result<CpuState> {
        // SAFETY: affinity 来自加载器的 CPU 表，层级零只查询该 PE。
        let state = unsafe { C::PSCI_CONDUIT.invoke(PsciFunction::Affinity, affinity, 0, 0) };
        CpuState::try_from(u64::from(state.cast_unsigned())).ok_or_else(denied)
    }

    pub(crate) unsafe fn invoke_power_control<C: KernelConfig>(
        &mut self,
        request: &Invocation,
    ) -> Result<()> {
        let op = PowerControlOp::try_from(request.label).ok_or_else(denied)?;
        // SAFETY: 分发已匹配 PowerControl 类型。
        let rights = unsafe { PowerControlCap::unchecked_from(&(*request.slot).cap) }.rights();
        if !rights.contains(op.required_right()) {
            return Err(denied());
        }
        let args = usize::from(matches!(op, PowerControlOp::CpuState | PowerControlOp::Online));
        request.require(args, 0)?;
        if request.length() != args || request.extra_count() != 0 {
            return Err(denied());
        }
        match op {
            PowerControlOp::CpuState | PowerControlOp::Online => {
                let cpu = unsafe { request.word(0) };
                let cpus = self.topology.cpus;
                if cpu >= cpus.len() as u64 {
                    return Err(InvocationError::argument(ErrorCode::InvalidArgument, 0));
                }
                let cpu =
                    arch::word_to_usize(arch::mask_index_for_speculation(cpu, cpus.len() as u64));
                // SAFETY: 掩码保持已校验的下标不变。
                let target = unsafe { cpus.get_unchecked(cpu) };
                if op == PowerControlOp::CpuState {
                    let state = if cpu == self.cpuid() {
                        CpuState::Online
                    } else {
                        Self::remote_cpu_state::<C>(target.affinity)?
                    };
                    self.syscall.set_word_reply(state.value());
                } else {
                    if cpu == self.cpuid() {
                        return Err(InvocationError::new(ErrorCode::ResourceBusy));
                    }
                    // SAFETY: 目标和常驻入口来自同一条启动记录，恢复现场由目标核自行取得。
                    let status = unsafe {
                        C::PSCI_CONDUIT.invoke(
                            PsciFunction::On,
                            target.affinity,
                            target.resume.value(),
                            0,
                        )
                    };
                    finish_cpu_on(status)?;
                }
                Ok(())
            },
            PowerControlOp::SystemOff | PowerControlOp::SystemReset => {
                let function = if op == PowerControlOp::SystemOff {
                    PsciFunction::SystemOff
                } else {
                    PsciFunction::SystemReset
                };
                unsafe { C::PSCI_CONDUIT.invoke(function, 0, 0, 0) };
                Err(denied())
            },
            PowerControlOp::SuspendLight => {
                let state = C::SUSPEND.light.as_ref().ok_or_else(denied)?;
                unsafe { arch::sleep::<C>(self, request.thread, state, SleepMode::Light) }
            },
            PowerControlOp::SuspendDeep => {
                let state = C::SUSPEND.deep.as_ref().ok_or_else(denied)?;
                for (cpu, target) in self.topology.cpus.iter().enumerate() {
                    if cpu != self.cpuid()
                        && Self::remote_cpu_state::<C>(target.affinity)? != CpuState::Off
                    {
                        return Err(InvocationError::new(ErrorCode::ResourceBusy));
                    }
                }
                unsafe { arch::sleep::<C>(self, request.thread, state, SleepMode::Deep) }
            },
            PowerControlOp::Offline => {
                // 管理应用负责协调下线顺序。固件中须还能看到另一颗在线的核。
                for (cpu, target) in self.topology.cpus.iter().enumerate() {
                    if cpu != self.cpuid()
                        && Self::remote_cpu_state::<C>(target.affinity)? == CpuState::Online
                    {
                        return unsafe {
                            arch::sleep::<C>(
                                self,
                                request.thread,
                                &OFFLINE_STATE,
                                SleepMode::Offline,
                            )
                        };
                    }
                }
                Err(InvocationError::new(ErrorCode::ResourceBusy))
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use moa_uapi::ErrorCode;

    use super::finish_cpu_on;
    use crate::syscall::InvocationError;

    #[test]
    fn translates_cpu_on_results() {
        assert_eq!(finish_cpu_on(0), Ok(()));
        for status in [-4, -5] {
            assert_eq!(finish_cpu_on(status), Err(InvocationError::new(ErrorCode::ResourceBusy)));
        }
        assert_eq!(finish_cpu_on(-3), Err(InvocationError::new(ErrorCode::IllegalOperation)));
    }
}
