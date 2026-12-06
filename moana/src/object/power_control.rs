// SPDX-License-Identifier: Apache-2.0
//! 运行期电源管理。跨核操作只接受逻辑核号，由本核私有的启动拓扑提供目标 affinity 和恢复地址。

use moa_boot::PsciFunction;
use moa_uapi::{CpuState, ErrorCode, PowerControlOp};

use crate::arch;
use crate::config::KernelConfig;
use crate::kernel::KernelState;
use crate::syscall::{Invocation, InvocationError};

const fn denied() -> InvocationError {
    InvocationError::new(ErrorCode::IllegalOperation)
}

const fn finish_cpu_on(status: i32) -> Result<(), InvocationError> {
    const PSCI_ALREADY_ON: i32 = -4;
    const PSCI_ON_PENDING: i32 = -5;

    match status {
        0 => Ok(()),
        PSCI_ALREADY_ON | PSCI_ON_PENDING => Err(InvocationError::new(ErrorCode::ResourceBusy)),
        _ => Err(denied()),
    }
}

impl KernelState {
    fn cpu_state<C: KernelConfig>(&self, cpu: usize) -> Result<CpuState, InvocationError> {
        if cpu == self.topology.cpuid {
            return Ok(CpuState::Online);
        }
        // SAFETY: affinity 来自加载器的 CPU 表，层级零只查询该 PE。
        let state = unsafe {
            C::PSCI_CONDUIT.invoke(PsciFunction::Affinity, self.topology.cpus[cpu].affinity, 0, 0)
        };
        u64::try_from(state).ok().and_then(CpuState::try_from).ok_or_else(denied)
    }

    pub(crate) unsafe fn invoke_power_control<C: KernelConfig>(
        &mut self,
        request: &Invocation,
    ) -> Result<(), InvocationError> {
        let op = PowerControlOp::try_from(request.label).ok_or_else(denied)?;
        let rights = unsafe { (*request.slot).cap.rights() };
        if !rights.contains(op.required_right()) {
            return Err(denied());
        }
        let args = usize::from(matches!(op, PowerControlOp::CpuState | PowerControlOp::Online));
        request.require(args, 0)?;
        if request.length != args || request.extra_count != 0 {
            return Err(denied());
        }
        match op {
            PowerControlOp::CpuState | PowerControlOp::Online => {
                let cpu = arch::word_to_usize(unsafe { request.word(0) });
                if cpu >= self.topology.cpus.len() {
                    return Err(InvocationError::argument(ErrorCode::InvalidArgument, 0));
                }
                if op == PowerControlOp::CpuState {
                    self.syscall.result[0] = self.cpu_state::<C>(cpu)?.value();
                    self.syscall.result_len = 1;
                } else {
                    if cpu == self.topology.cpuid {
                        return Err(InvocationError::new(ErrorCode::ResourceBusy));
                    }
                    let target = &self.topology.cpus[cpu];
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
            PowerControlOp::Offline
            | PowerControlOp::SuspendDeep
            | PowerControlOp::SuspendLight => {
                if op == PowerControlOp::SuspendDeep {
                    for cpu in 0..self.topology.cpus.len() {
                        if cpu != self.topology.cpuid && self.cpu_state::<C>(cpu)? != CpuState::Off
                        {
                            return Err(InvocationError::new(ErrorCode::ResourceBusy));
                        }
                    }
                }
                if op == PowerControlOp::Offline {
                    // 管理应用负责协调下线顺序。固件中须还能看到另一颗在线的核。
                    let mut online = false;
                    for cpu in 0..self.topology.cpus.len() {
                        if cpu != self.topology.cpuid
                            && self.cpu_state::<C>(cpu)? == CpuState::Online
                        {
                            online = true;
                            break;
                        }
                    }
                    if !online {
                        return Err(InvocationError::new(ErrorCode::ResourceBusy));
                    }
                }
                #[cfg(all(
                    target_arch = "aarch64",
                    target_os = "none",
                    target_abi = "softfloat"
                ))]
                return unsafe { arch::sleep::<C>(self, request.thread, op) };
                #[cfg(not(all(
                    target_arch = "aarch64",
                    target_os = "none",
                    target_abi = "softfloat"
                )))]
                Err(denied())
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
