// SPDX-License-Identifier: Apache-2.0
//! Runtime power management. Cross-core operations accept only logical core IDs, with target
//! affinity and recovery address provided by this core's private startup topology.

use moa_boot::PsciFunction;
use moa_time::Tick;
use moa_uapi::{CpuState, ErrorCode, PowerControlOp};

use crate::arch;
use crate::arch::SleepMode;
use crate::config::{KernelConfig, SuspendState};
use crate::kernel::{Cap, CapabilityKind, KernelState};
use crate::syscall::{Invocation, InvocationError, Result};

pub(crate) type PowerControlCap = Cap<{ CapabilityKind::PowerControl }>;

const OFFLINE_STATE: SuspendState = SuspendState {
    parameter: 0,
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
        // SAFETY: Affinity comes from the CPU table of the loader. Level Zero only queries this PE.
        let state = unsafe { C::PSCI_CONDUIT.invoke(PsciFunction::Affinity, affinity, 0, 0) };
        CpuState::try_from(u64::from(state.cast_unsigned())).ok_or_else(denied)
    }

    pub(crate) unsafe fn invoke_power_control<C: KernelConfig>(
        &mut self,
        request: &Invocation,
    ) -> Result<()> {
        let op = PowerControlOp::try_from(request.label).ok_or_else(denied)?;
        // SAFETY: Distributes matched PowerControl types.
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
                // SAFETY: The mask preserves the valid index unchanged.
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
                    // SAFETY: The target and resident entry points come from the same boot record.
                    // The target core restores its own context.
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
                // The application manager is responsible for coordinating the shutdown order.
                // Firmware still shows another core online.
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
